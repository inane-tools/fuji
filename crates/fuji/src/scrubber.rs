//! Geometry of the timeline scrubber: the strip beside the gallery that maps
//! the whole library onto the height of the window.
//!
//! The newest year is at the top of the track and the oldest at the bottom.
//! Each year's share follows how much it holds, with a floor: part of the
//! track is shared out evenly, so a quiet year still has room for its line
//! and name. Within a year the track is linear.

use std::rc::Rc;

use crate::layout::MonthMark;

/// The share of the track given out evenly, whatever each year holds.
const EVEN_SHARE: f32 = 0.35;

#[derive(Clone, Debug)]
pub struct Track {
    /// Height of the whole gallery.
    pub content: f32,
    /// Height of the visible part.
    pub viewport: f32,
    /// Length of the track on screen.
    pub length: f32,
    /// (scroll position, track position) pairs, both increasing.
    stops: Rc<[(f32, f32)]>,
}

impl Track {
    /// A track over sections starting at `marks` (content positions, top
    /// to bottom, after the first section's start at 0), each given a share
    /// by its height, above a floor.
    pub fn new(content: f32, viewport: f32, length: f32, marks: &[f32]) -> Self {
        let max = (content - viewport).max(0.);
        let mut edges = vec![0.];
        edges.extend(marks.iter().map(|y| y.clamp(0., max)));
        edges.push(max);
        // Sections squeezed to nothing (past the end of scrolling) get none.
        let shown = edges.windows(2).filter(|w| w[1] > w[0]).count().max(1) as f32;
        let mut stops = Vec::with_capacity(edges.len());
        stops.push((0., 0.));
        let mut sum = 0.;
        for w in edges.windows(2) {
            let height = w[1] - w[0];
            if height > 0. && max > 0. {
                sum += EVEN_SHARE / shown + (1. - EVEN_SHARE) * height / max;
            }
            stops.push((w[1], sum * length));
        }
        Self {
            content,
            viewport,
            length,
            stops: stops.into(),
        }
    }

    /// A track with a section for each year of `months` (newest first).
    pub fn by_year(content: f32, viewport: f32, length: f32, months: &[MonthMark]) -> Self {
        let starts: Vec<f32> = year_starts(months).skip(1).map(|(y, _)| y).collect();
        Self::new(content, viewport, length, &starts)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content - self.viewport).max(0.)
    }

    /// Track position (0 to `length`) for the gallery scrolled to `scroll`.
    pub fn position(&self, scroll: f32) -> f32 {
        if self.max_scroll() <= 0. {
            return 0.;
        }
        interpolate(&self.stops, scroll, |s| s.0, |s| s.1)
    }

    /// Where to scroll the gallery for a track position.
    pub fn scroll_for(&self, position: f32) -> f32 {
        if self.length <= 0. {
            return 0.;
        }
        interpolate(&self.stops, position, |s| s.1, |s| s.0)
    }
}

/// Piecewise-linear lookup: `value` at `x` along increasing `key`s.
fn interpolate(
    stops: &[(f32, f32)],
    x: f32,
    key: impl Fn(&(f32, f32)) -> f32,
    value: impl Fn(&(f32, f32)) -> f32,
) -> f32 {
    let i = stops.partition_point(|s| key(s) <= x);
    if i == 0 {
        return stops.first().map_or(0., &value);
    }
    if i >= stops.len() {
        return stops.last().map_or(0., &value);
    }
    let (a, b) = (stops[i - 1], stops[i]);
    let span = key(&b) - key(&a);
    if span <= 0. {
        value(&b)
    } else {
        value(&a) + (x - key(&a)) / span * (value(&b) - value(&a))
    }
}

/// Where each year starts in the gallery, newest first.
fn year_starts(months: &[MonthMark]) -> impl Iterator<Item = (f32, i16)> + '_ {
    months
        .iter()
        .enumerate()
        .filter(|(i, mark)| *i == 0 || months[i - 1].year != mark.year)
        .map(|(_, mark)| (mark.y, mark.year))
}

/// A line for each year where its share of the track begins.
pub struct Year {
    pub position: f32,
    pub year: i16,
    /// Whether there's room to name it: names stay `min_gap` apart, and the
    /// newest and oldest years are always named.
    pub named: bool,
}

pub fn years(months: &[MonthMark], track: &Track, min_gap: f32) -> Vec<Year> {
    let mut years: Vec<Year> = year_starts(months)
        .map(|(y, year)| Year {
            position: if y <= months[0].y {
                0.
            } else {
                track.position(y)
            },
            year,
            named: false,
        })
        .collect();
    // Lines squeezed into one place show once.
    years.dedup_by(|below, above| below.position - above.position < 1.);
    let last = years.len().saturating_sub(1);
    let mut named_at: Option<f32> = None;
    for i in 0..years.len() {
        let room = named_at.is_none_or(|above| years[i].position - above >= min_gap);
        // Leave room above the oldest, which is always named.
        let before_last = i == last
            || years
                .get(last)
                .is_none_or(|l| l.position - years[i].position >= min_gap);
        if i == 0 || i == last || (room && before_last) {
            years[i].named = true;
            named_at = Some(years[i].position);
        }
    }
    years
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear() -> Track {
        Track::new(10_500., 500., 400., &[])
    }

    fn mark(y: f32, year: i16, month: i8) -> MonthMark {
        MonthMark { y, year, month }
    }

    #[test]
    fn positions_and_scroll_round_trip() {
        let track = linear();
        assert_eq!(track.max_scroll(), 10_000.);
        assert_eq!(track.position(0.), 0.);
        assert_eq!(track.position(5_000.), 200.);
        assert_eq!(track.position(99_999.), 400.);
        assert_eq!(track.scroll_for(200.), 5_000.);
        assert_eq!(track.scroll_for(-50.), 0.);
        assert_eq!(track.scroll_for(900.), 10_000.);
    }

    #[test]
    fn short_galleries_dont_divide_by_zero() {
        let track = Track::new(300., 500., 400., &[100.]);
        assert_eq!(track.position(100.), 0.);
        assert_eq!(track.scroll_for(200.), 0.);
    }

    #[test]
    fn years_share_by_size_above_a_floor() {
        // A huge 2026, a small 2025, a middling 2024.
        let months = [
            mark(0., 2026, 11),
            mark(5_000., 2026, 3),
            mark(9_000., 2025, 12),
            mark(9_200., 2024, 8),
        ];
        let track = Track::by_year(12_500., 500., 300., &months);
        let years = years(&months, &track, 16.);
        let at: Vec<(f32, i16, bool)> = years
            .iter()
            .map(|y| (y.position, y.year, y.named))
            .collect();
        // 2026: 35 + 146.25 of 300, 2025: 35 + 3.25, 2024: the rest.
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(at[1].0, 181.25) && near(at[2].0, 219.5), "{at:?}");
        assert!(at.iter().all(|y| y.2));
        assert_eq!(track.position(12_000.), 300.);
        for y in [0., 4_000., 9_100., 12_000.] {
            assert!((track.scroll_for(track.position(y)) - y).abs() < 0.5, "{y}");
        }
    }

    #[test]
    fn crowded_years_keep_their_lines_and_the_ends_their_names() {
        // 40 years of 1,000 px on a 400 px track: 10 px each.
        let months: Vec<MonthMark> = (0..40)
            .map(|i| mark(i as f32 * 1_000., 2025 - i as i16, 6))
            .collect();
        let track = Track::by_year(40_000. + 500., 500., 400., &months);
        let years = years(&months, &track, 16.);
        assert_eq!(years.len(), 40);
        assert!(years[0].named && years[0].year == 2025);
        assert!(years[39].named && years[39].year == 1986);
        let named: Vec<f32> = years
            .iter()
            .filter(|y| y.named)
            .map(|y| y.position)
            .collect();
        assert!(named.windows(2).all(|w| w[1] - w[0] >= 16.), "{named:?}");
    }
}
