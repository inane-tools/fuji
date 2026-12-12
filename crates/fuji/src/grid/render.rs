//! Drawing the gallery: header, mosaic, tiles, scrubber and menus.

use super::*;

impl PhotoGrid {
    // ---- Rendering --------------------------------------------------------------

    /// Lay the gallery out for `width`. Returns whether it only stretched
    /// the rows it had (the window is being resized): they re-flow once
    /// the size has settled.
    pub(super) fn ensure_layout(&mut self, width: f32) -> bool {
        let top = self.top_space();
        let params = layout::Params {
            width,
            padding_x: GRID_PADDING,
            padding_right: SCRUBBER_WIDTH - GRID_PADDING,
            target_height: self.row_height.get(),
            gap: TILE_GAP,
            top_padding: top,
        };
        let resized = self
            .layout
            .as_ref()
            .filter(|l| (l.width - width).abs() > 0.5 && l.rows.first().is_none_or(|r| r.y == top));
        if let Some(old) = resized.map(|l| l.width)
            && !self.layout_dirty
            && width > 0.
        {
            let now = Instant::now();
            // Dragging the window's edge: small steps in quick succession.
            // A big jump (maximizing) re-flows at once.
            let dragging = self.resized_at.is_some_and(|at| now - at < RESIZE_SETTLE)
                && (width - old).abs() / old < 0.15;
            self.resized_at = Some(now);
            if dragging && let Some(layout) = self.layout.as_mut() {
                layout.stretch(width, params);
                return true;
            }
        }
        let stale = self.layout.as_ref().is_none_or(|l| {
            (l.width - width).abs() > 0.5 || l.rows.first().is_some_and(|r| r.y != top)
        });
        if !(self.layout_dirty || stale) || width <= 0. {
            return false;
        }
        self.layout = Some(layout::build(&self.index, &self.days, params));
        self.layout_dirty = false;
        false
    }

    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sync_status: Option<SharedString> = match (&self.scan, &self.state) {
            (Some(scan), LoadState::Ready) if scan.progressive => Some(
                format!(
                    "Loading {} of {}\u{2026}",
                    group_digits(self.index.len()),
                    group_digits(scan.count)
                )
                .into(),
            ),
            (Some(_), _) => Some("Updating\u{2026}".into()),
            _ => None,
        };
        // A device's search in progress says so in words, here once there
        // are results to show (before that, the empty gallery says it).
        let status = self
            .device_pending
            .as_ref()
            .filter(|_| !self.index.is_empty())
            .map(|name| SharedString::from(format!("Asking {name}\u{2026}")))
            .or(sync_status);
        let count = self.count_text();
        let chosen = self.selected.len();

        let tools = if chosen > 0 {
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(
                    div()
                        .mr(px(8.))
                        .text_sm()
                        .text_color(theme::accent_text())
                        .child(format!("{} selected", group_digits(chosen))),
                )
                // Plain icons, as in the viewer's bar.
                .child(
                    ui::icon_button(
                        "selection-copy",
                        "copy",
                        cx.listener(|this, _, window, cx| {
                            this.copy_selection(&CopySelection, window, cx)
                        }),
                    )
                    .tooltip(ui::tooltip("Copy (Ctrl+C)")),
                )
                .child(
                    ui::icon_button(
                        "selection-download",
                        "download",
                        cx.listener(|this, _, window, cx| {
                            this.download_selection(&DownloadSelection, window, cx)
                        }),
                    )
                    .tooltip(ui::tooltip("Download (Ctrl+S)")),
                )
                .when(self.can_favorite(), |el| {
                    let all = self.all_favorite(&self.selected.iter().copied().collect::<Vec<_>>());
                    el.child(
                        ui::icon_button(
                            "selection-favorite",
                            if all { "heart-fill" } else { "favorites" },
                            cx.listener(|this, _, window, cx| {
                                this.favorite_selection(&FavoriteSelection, window, cx)
                            }),
                        )
                        .tooltip(ui::tooltip(if all {
                            "Unfavorite (.)"
                        } else {
                            "Favorite (.)"
                        })),
                    )
                })
                .when(self.can_add_to_album(), |el| {
                    el.child(
                        ui::icon_button(
                            "selection-add-to-album",
                            "album-add",
                            cx.listener(|this, event: &ClickEvent, window, cx| {
                                // Under the button, its right edge near the pointer.
                                let at = event.position();
                                let position = point(at.x + px(16.), at.y + px(24.));
                                let indices = this.selected.iter().copied().collect();
                                this.open_album_picker(
                                    indices,
                                    position,
                                    gpui::Corner::TopRight,
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .tooltip(ui::tooltip("Add to Album (A)")),
                    )
                })
                .when(self.can_delete(), |el| {
                    el.child(
                        ui::icon_button(
                            "selection-delete",
                            "deleted",
                            cx.listener(|this, _, window, cx| {
                                this.delete_selection(&DeleteSelection, window, cx)
                            }),
                        )
                        .tooltip(ui::tooltip("Delete (Del)")),
                    )
                })
                .child(
                    ui::icon_button(
                        "selection-clear",
                        "close",
                        cx.listener(|this, _, _, cx| this.clear_selection(cx)),
                    )
                    .tooltip(ui::tooltip("Clear selection (Esc)")),
                )
                .with_animation("selection-tools", anim::ease(anim::NORMAL), |el, t| {
                    el.opacity(t)
                })
                .into_any_element()
        } else {
            div().into_any_element()
        };

        // Under the title: search results' count.
        let subtitle: Vec<String> = count.into_iter().collect();
        // In the library, only while there's something to say or do.
        let stays = self.header_stays();
        // Scrolled past a month's title, it stays at the top, where the
        // first month's sits.
        let month = (!stays).then(|| self.scrolled_month()).flatten();
        let visible =
            stays || month.is_some() || chosen > 0 || status.is_some() || self.error.is_some();
        let mut translucent = theme::surface();
        translucent.a = 0.94;

        // Status, errors and the selection's tools, at the right.
        let end =
            div()
                // Scrolling goes through to the mosaic; clicks don't.
                .block_mouse_except_scroll()
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                // In the library, a pill on the first month's line, so the
                // month's name stays in view beside it.
                .when(!stays, |el| {
                    el.h(theme::CONTROL_HEIGHT)
                        .px(px(12.))
                        .rounded(theme::RADIUS_CONTROL)
                        .bg(theme::panel())
                        .shadow(vec![gpui::BoxShadow {
                            color: gpui::black().opacity(0.3),
                            offset: point(px(0.), px(2.)),
                            blur_radius: px(8.),
                            spread_radius: px(0.),
                        }])
                })
                .when_some(status, |el, status| {
                    el.child(div().text_xs().text_color(theme::text_meta()).child(
                        ui::loading_status("header-status", status, theme::text_meta()),
                    ))
                })
                .when_some(self.error.clone(), |el, error| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(icon("warning", px(14.), theme::danger()))
                            .child(div().text_color(theme::danger()).child(error))
                            .child(retry_link(cx)),
                    )
                })
                .when(matches!(self.state, LoadState::Ready), |el| el.child(tools));

        div()
            .absolute()
            .top_0()
            .left_0()
            // Clear of the scrubber.
            .right(px(SCRUBBER_WIDTH))
            .flex()
            .items_center()
            .gap_3()
            // Lined up with the photos: they end where the scrubber starts.
            .pl(px(GRID_PADDING))
            .map(|el| {
                if stays {
                    // Flat and translucent: the photos pass faintly under it.
                    el.block_mouse_except_scroll()
                        .pt(px(10.))
                        .pb(px(12.))
                        .bg(translucent)
                } else {
                    // Centered on the first month's name.
                    el.h(px(TOP_SPACE
                        + 2. * (layout::MONTH_HEIGHT
                            - layout::MONTH_LABEL_BOTTOM
                            - layout::MONTH_LABEL_LINE / 2.)))
                        .pt(px(TOP_SPACE))
                        .when(month.is_some(), |el| {
                            el.block_mouse_except_scroll().bg(translucent)
                        })
                }
            })
            .when(!visible, |el| el.hidden())
            .when(stays, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div().flex().items_center().gap(px(4.)).child(
                                div()
                                    .text_size(px(24.))
                                    .line_height(px(layout::MONTH_LABEL_LINE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child(self.title.clone()),
                            ),
                        )
                        .child(
                            div()
                                .h(px(18.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(13.))
                                .children(subtitle.into_iter().enumerate().map(|(i, part)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .when(i > 0, |el| {
                                            el.child(
                                                div()
                                                    .text_color(theme::text_meta())
                                                    .child("\u{00b7}"),
                                            )
                                        })
                                        .child(
                                            div()
                                                .when(i == 0, |el| {
                                                    el.font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme::text_title())
                                                })
                                                .when(i > 0, |el| el.text_color(theme::text_meta()))
                                                .child(part),
                                        )
                                })),
                        ),
                )
            })
            .children(month.map(|month| {
                div()
                    .text_size(px(24.))
                    .line_height(px(layout::MONTH_LABEL_LINE))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::text())
                    .child(month)
            }))
            .child(div().flex_1())
            .child(end)
    }

    pub(super) fn render_menu(
        &self,
        menu: &OpenMenu,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        // Each entry runs against the grid, once the menu has closed.
        let run = |f: fn(&mut Self, &[usize], &mut Window, &mut Context<Self>),
                   targets: Vec<usize>| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| f(this, &targets, window, cx))
                    .ok();
            }
        };
        let mut items = Vec::new();
        match &menu.kind {
            MenuKind::Items(targets) => {
                let many = targets.len() > 1;
                if !many {
                    items.push(MenuItem::new(
                        "open",
                        "Open",
                        run(
                            |this, t, window, cx| this.open_viewer(t[0], window, cx),
                            targets.clone(),
                        ),
                    ));
                }
                items.push(
                    MenuItem::new(
                        "copy",
                        if many {
                            format!("Copy {} items", targets.len())
                        } else {
                            "Copy".into()
                        },
                        run(|this, t, _, cx| this.copy(t.to_vec(), cx), targets.clone()),
                    )
                    .hint("Ctrl+C"),
                );
                items.push(
                    MenuItem::new(
                        "download",
                        if many {
                            format!("Download {} originals\u{2026}", targets.len())
                        } else {
                            "Download original\u{2026}".into()
                        },
                        run(
                            |this, t, _, cx| this.download(t.to_vec(), cx),
                            targets.clone(),
                        ),
                    )
                    .hint("Ctrl+S"),
                );
                let all_selected = targets.iter().all(|ix| self.selected.contains(ix));
                items.push(
                    MenuItem::new(
                        "select",
                        if all_selected { "Deselect" } else { "Select" },
                        run(
                            |this, t, _, cx| {
                                if t.iter().all(|ix| this.selected.contains(ix)) {
                                    for ix in t {
                                        this.selected.remove(ix);
                                    }
                                } else {
                                    this.selected.extend(t.iter().copied());
                                    this.select_anchor = t.first().copied();
                                }
                                cx.notify();
                            },
                            targets.clone(),
                        ),
                    )
                    .separated(),
                );
                if !self.selected.is_empty() {
                    items.push(MenuItem::new(
                        "close",
                        "Clear selection",
                        run(|this, _, _, cx| this.clear_selection(cx), Vec::new()),
                    ));
                }
                if self.can_add_to_album() {
                    items.extend(self.add_to_last_album_item(targets.clone(), cx));
                    items.push(self.add_to_album_item(
                        targets.clone(),
                        menu.position,
                        if many {
                            format!("Add {} items to Album\u{2026}", targets.len())
                        } else {
                            "Add to Album\u{2026}".into()
                        },
                        cx,
                    ));
                }
                if self.can_favorite() {
                    let verb = if self.all_favorite(targets) {
                        "Unfavorite"
                    } else {
                        "Favorite"
                    };
                    items.push(
                        MenuItem::new(
                            "favorites",
                            if many {
                                format!("{verb} {} items", targets.len())
                            } else {
                                verb.into()
                            },
                            run(
                                |this, t, _, cx| this.toggle_favorite(t.to_vec(), cx),
                                targets.clone(),
                            ),
                        )
                        .hint(".")
                        .separated(),
                    );
                }
                if self.can_delete() {
                    items.push(
                        MenuItem::new(
                            "deleted",
                            if many {
                                format!("Delete {} items\u{2026}", targets.len())
                            } else {
                                "Delete\u{2026}".into()
                            },
                            run(
                                |this, t, _, cx| this.ask_delete(t.to_vec(), cx),
                                targets.clone(),
                            ),
                        )
                        .hint("Del")
                        .separated(),
                    );
                }
            }
            MenuKind::Background => {
                items.push(MenuItem::new(
                    "upload",
                    "Upload photos and videos\u{2026}",
                    run(
                        |this, _, window, cx| this.pick_uploads(window, cx),
                        Vec::new(),
                    ),
                ));
                items.push(
                    MenuItem::new(
                        "copy",
                        "Paste to add to iCloud",
                        run(|this, _, _, cx| this.paste(cx), Vec::new()),
                    )
                    .hint("Ctrl+V"),
                );
                items.push(
                    MenuItem::new(
                        "select",
                        "Select all",
                        run(
                            |this, _, window, cx| this.select_all(&SelectAll, window, cx),
                            Vec::new(),
                        ),
                    )
                    .hint("Ctrl+A"),
                );
                items.push(
                    MenuItem::new(
                        "plus",
                        "Zoom in",
                        run(
                            |this, _, window, cx| this.zoom_in(&ZoomIn, window, cx),
                            Vec::new(),
                        ),
                    )
                    .hint("Ctrl+=")
                    .separated(),
                );
                items.push(
                    MenuItem::new(
                        "minus",
                        "Zoom out",
                        run(
                            |this, _, window, cx| this.zoom_out(&ZoomOut, window, cx),
                            Vec::new(),
                        ),
                    )
                    .hint("Ctrl+-"),
                );
            }
            MenuKind::Header { first } => {
                let first = *first;
                let year = self
                    .days
                    .get(first)
                    .copied()
                    .flatten()
                    .map(|day| day.year());
                let mut spans = vec![(Span::Month, "month".to_string())];
                if let Some(year) = year {
                    spans.push((Span::Year, format!("all of {year}")));
                }
                for (span, what) in spans {
                    let verb = if self.span_selected(first, span) {
                        "Deselect"
                    } else {
                        "Select"
                    };
                    let label = match span {
                        Span::Year => format!("{verb} {what}"),
                        _ => format!("{verb} this {what}"),
                    };
                    let this = this.clone();
                    items.push(MenuItem::new("select", label, move |_, cx| {
                        this.update(cx, |this, cx| this.toggle_span(first, span, cx))
                            .ok();
                    }));
                }
                if !self.selected.is_empty() {
                    items.push(
                        MenuItem::new(
                            "close",
                            "Clear selection",
                            run(|this, _, _, cx| this.clear_selection(cx), Vec::new()),
                        )
                        .separated(),
                    );
                }
            }
            MenuKind::Viewer(index) => {
                let target = vec![*index];
                items.push(
                    MenuItem::new(
                        "copy",
                        "Copy",
                        run(|this, t, _, cx| this.copy(t.to_vec(), cx), target.clone()),
                    )
                    .hint("Ctrl+C"),
                );
                items.push(
                    MenuItem::new(
                        "download",
                        "Download original\u{2026}",
                        run(
                            |this, t, _, cx| this.download(t.to_vec(), cx),
                            target.clone(),
                        ),
                    )
                    .hint("Ctrl+S"),
                );
                if self.can_add_to_album() {
                    items.extend(self.add_to_last_album_item(target.clone(), cx));
                    items.push(self.add_to_album_item(
                        target.clone(),
                        menu.position,
                        "Add to Album\u{2026}".into(),
                        cx,
                    ));
                }
                if self.can_favorite() {
                    let verb = if self.all_favorite(&target) {
                        "Unfavorite"
                    } else {
                        "Favorite"
                    };
                    items.push(
                        MenuItem::new(
                            "favorites",
                            verb,
                            run(
                                |this, t, _, cx| this.toggle_favorite(t.to_vec(), cx),
                                target.clone(),
                            ),
                        )
                        .hint(".")
                        .separated(),
                    );
                }
                if self.can_delete() {
                    items.push(
                        MenuItem::new(
                            "deleted",
                            "Delete\u{2026}",
                            run(|this, t, _, cx| this.ask_delete(t.to_vec(), cx), target),
                        )
                        .hint("Del"),
                    );
                }
            }
        }
        let this = cx.weak_entity();
        ui::context_menu(menu.serial, menu.position, items, move |_, cx| {
            this.update(cx, |this, cx| {
                this.menu = None;
                cx.notify();
            })
            .ok();
        })
    }

    pub(super) fn render_upload_dialog(
        &self,
        upload: &PendingUpload,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = upload.items.len();
        let title = if count == 1 {
            "Add to iCloud Photos?".to_string()
        } else {
            format!("Add {count} items to iCloud Photos?")
        };
        let mut names: Vec<&str> = upload
            .items
            .iter()
            .take(3)
            .map(|i| i.name.as_str())
            .collect();
        if count > 3 {
            names.push("\u{2026}");
        }
        let body = format!(
            "{} will be uploaded to your library and appear on all your devices.",
            names.join(", ")
        );
        let confirm = cx.weak_entity();
        let cancel = cx.weak_entity();
        ui::confirm_dialog(
            title,
            body,
            "Add",
            move |_, cx| {
                confirm.update(cx, |this, cx| this.confirm_upload(cx)).ok();
            },
            move |_, cx| {
                cancel
                    .update(cx, |this, cx| {
                        this.pending_upload = None;
                        cx.notify();
                    })
                    .ok();
            },
        )
    }
    pub(super) fn render_mosaic(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The scroll area's size from the last frame; before the first
        // frame, estimate from the window.
        let bounds = self.scroll.bounds();
        let width = if bounds.size.width > px(0.) {
            f32::from(bounds.size.width)
        } else {
            f32::from(window.viewport_size().width)
        };
        let viewport_h = if bounds.size.height > px(0.) {
            f32::from(bounds.size.height)
        } else {
            f32::from(window.viewport_size().height)
        };

        // Zoom: re-lay out at the eased row height, holding the anchor still.
        let zooming = self.row_height.tick(ZOOM_RATE, 0.25);
        if zooming {
            self.layout_dirty = true;
            window.request_animation_frame();
        }
        // A new width re-flows the rows: keep the photo at the top in place.
        if self.zoom_anchor.is_none()
            && self.top() > 0.
            && self
                .layout
                .as_ref()
                .is_some_and(|l| (l.width - width).abs() > 0.5)
        {
            self.zoom_anchor = self.anchor_at(self.top_space());
        }
        if self.ensure_layout(width) {
            // Re-flow once the size has rested.
            self._resize_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RESIZE_SETTLE).await;
                this.update(cx, |this, cx| {
                    // Keep the photo at the top in place through it.
                    if this.zoom_anchor.is_none() && this.top() > 0. {
                        this.zoom_anchor = this.anchor_at(this.top_space());
                    }
                    this.layout_dirty = true;
                    cx.notify();
                })
                .ok();
            }));
        }
        let Some(layout) = self.layout.take() else {
            return div().flex_1().into_any_element();
        };
        self.max_scroll = (layout.height - viewport_h).max(0.);
        if let Some(anchor) = &self.zoom_anchor {
            if let Some(row) = layout.row_of_item(anchor.index) {
                let top = row.y + anchor.fraction * row.height - anchor.screen_y;
                self.jump_to(top.clamp(0., self.max_scroll));
            }
            if !zooming {
                self.zoom_anchor = None;
            }
        }
        if !zooming && (Settings::get(cx).row_height - self.row_height.get()).abs() > 0.01 {
            // The zoom settled: remember it.
            let height = self.row_height.get();
            cx.defer(move |cx| Settings::update(cx, |settings| settings.row_height = height));
        }

        // Scroll: ease toward where the wheel or the scrubber pointed.
        if self.scroller.is_moving() {
            self.scroller
                .set(self.scroller.target().min(self.max_scroll));
            self.scroller.tick(SCROLL_RATE, 0.5);
            let top = self.scroller.get();
            self.scroll.set_offset(point(px(0.), px(-top)));
            window.request_animation_frame();
        }
        let top = self.top().clamp(0., self.max_scroll);
        let flying = self.scroller.is_moving()
            && !zooming
            && (self.scroller.target() - top).abs() > viewport_h * FLYING_VIEWPORTS;

        let rows = layout.rows_in(top - OVERSCAN, top + viewport_h + OVERSCAN);
        if !flying {
            // Thumbnails for what's on screen, top to bottom.
            let on_screen = layout.rows_in(top, top + viewport_h);
            let items = |rows: &[layout::Row]| -> Vec<usize> {
                rows.iter()
                    .filter_map(|row| match &row.kind {
                        RowKind::Tiles(tiles) => Some(tiles.iter().map(|t| t.index)),
                        _ => None,
                    })
                    .flatten()
                    .collect()
            };
            let visible = items(&layout.rows[on_screen.clone()]);
            // Then ahead: below first (nearest first), then above.
            let reach = viewport_h * LOOKAHEAD_VIEWPORTS;
            let below = on_screen.end..layout.rows_in(top, top + viewport_h + reach).end;
            let above = layout.rows_in(top - reach / 2., top).start..on_screen.start;
            let mut ahead = items(&layout.rows[below]);
            let mut behind = items(&layout.rows[above]);
            behind.reverse();
            ahead.append(&mut behind);
            // Zoomed far out, that's many tiles: keep each frame cheap.
            ahead.truncate(LOOKAHEAD_ITEMS);
            self.request_visible(&visible, &ahead, cx);
        }

        let selecting = !self.selected.is_empty();
        let menu_targets: &[usize] = match &self.menu {
            Some(OpenMenu {
                kind: MenuKind::Items(targets),
                ..
            }) => targets,
            _ => &[],
        };
        let mut children: Vec<AnyElement> = Vec::with_capacity(rows.len() * 6);
        let mut tiles_built = 0;
        for row in &layout.rows[rows] {
            match &row.kind {
                RowKind::Month(label) => children.push(
                    self.render_header_row(row, label, selecting, cx)
                        .items_end()
                        .pb(px(layout::MONTH_LABEL_BOTTOM))
                        .text_size(px(24.))
                        .line_height(px(layout::MONTH_LABEL_LINE))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::text())
                        .into_any_element(),
                ),
                RowKind::Tiles(tiles) => {
                    for t in tiles {
                        let Some(item) = self.index.get(t.index) else {
                            continue;
                        };
                        let thumb = (!flying)
                            .then(|| self.thumbs_ready.get(&item.asset_id()).cloned())
                            .flatten();
                        let look = TileLook {
                            selected: self.selected.contains(&t.index),
                            selecting,
                            highlighted: menu_targets.contains(&t.index),
                        };
                        tiles_built += 1;
                        children.push(
                            self.render_tile(t.index, item, thumb, look, cx)
                                .left(px(t.x))
                                .top(px(row.y))
                                .w(px(t.width))
                                .h(px(row.height))
                                .into_any_element(),
                        );
                    }
                }
            }
        }

        // Zoomed out, more tiles are on screen than the cache usually holds.
        let wanted = (tiles_built * 3 / 2).max(IMAGE_CACHE_SIZE);
        if wanted != self.image_cache_size && !zooming {
            self.image_cache_size = wanted;
            self.image_cache
                .update(cx, |cache, _| cache.set_capacity(wanted));
        }
        // Decode thumbnails no bigger than the tiles show them (once the
        // zoom settles, so it doesn't redo them on the way).
        if !zooming {
            let height =
                crate::image_cache::height_for(self.row_height.target(), window.scale_factor());
            self.image_cache
                .update(cx, |cache, _| cache.set_max_height(height));
        }

        let track = Track::by_year(
            layout.height,
            viewport_h,
            (viewport_h - self.scrubber_top() - SCRUBBER_INSET).max(1.),
            &layout.months,
        );
        self.track = Some(track.clone());
        let scale = window.scale_factor();
        let scrubber =
            (self.max_scroll > 0.).then(|| self.render_scrubber(&layout, track, top, scale, cx));
        let height = layout.height;
        self.layout = Some(layout);

        div()
            .image_cache(self.image_cache.clone())
            .id("gallery-area")
            .flex_1()
            .min_h_0()
            .relative()
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_press(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_press(cx)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, _| this.focus_handle.focus(window)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.focus_handle.focus(window);
                    this.open_menu(MenuKind::Background, event.position, cx);
                }),
            )
            .child(
                div()
                    .id("gallery")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(height))
                            .on_scroll_wheel(cx.listener(Self::on_wheel))
                            .children(children),
                    ),
            )
            .children(scrubber)
            .into_any_element()
    }

    /// A month's header. Its mark (on hover, or while selecting) selects
    /// everything under it; right-click offers the year too.
    pub(super) fn render_header_row(
        &self,
        row: &layout::Row,
        label: &str,
        selecting: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let first = row.first;
        let span = Span::Month;
        let chosen = selecting && self.span_selected(first, span);
        let group = SharedString::from(format!("header-{first}"));
        let mark = div()
            .id("mark")
            .size(px(18.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_span(first, span, cx);
                cx.stop_propagation();
            }))
            .map(|el| {
                if chosen {
                    el.bg(theme::accent())
                        .child(icon("check", px(11.), gpui::white()))
                } else {
                    el.border_2()
                        .border_color(theme::text_meta())
                        .opacity(if selecting { 0.8 } else { 0. })
                        .group_hover(group.clone(), |el| el.opacity(1.))
                }
            });
        div()
            .id(ElementId::NamedInteger("month-header".into(), first as u64))
            .group(group)
            .absolute()
            .left(px(GRID_PADDING))
            .right(px(SCRUBBER_WIDTH))
            .top(px(row.y))
            .h(px(row.height))
            .flex()
            .gap(px(10.))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.focus_handle.focus(window);
                    this.open_menu(MenuKind::Header { first }, event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .child(label.to_string())
            .child(
                // Centre the mark on the label's line.
                div()
                    .h(px(layout::MONTH_LABEL_LINE))
                    .flex()
                    .items_center()
                    .child(mark),
            )
    }

    pub(super) fn render_tile(
        &self,
        index: usize,
        item: &IndexItem,
        thumb: Option<Arc<Path>>,
        look: TileLook,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let group = SharedString::from(format!("tile-{index}"));
        let duration = match item.kind {
            Kind::Video(secs) => Some(format!("{}:{:02}", secs / 60, secs % 60)),
            _ => None,
        };
        let picture = div()
            .absolute()
            .overflow_hidden()
            .rounded(theme::RADIUS_TILE)
            .bg(theme::placeholder())
            .when_some(thumb, |el, path| {
                el.child(
                    img(path)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        // Fade in when the thumbnail arrives.
                        .with_animation(
                            ElementId::NamedInteger("thumb-fade".into(), index as u64),
                            anim::ease(180),
                            |el, t| el.opacity(t),
                        ),
                )
            })
            // Hover: one flat scrim step, no lift or glow.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .when(look.highlighted, |el| el.bg(gpui::white().opacity(0.12)))
                    .group_hover(group.clone(), |el| el.bg(gpui::white().opacity(0.07))),
            )
            .when_some(duration, |el, duration| {
                el.child(
                    badge()
                        .right(px(6.))
                        .child(icon("play-fill", px(10.), gpui::white()))
                        .child(duration),
                )
            })
            .when(item.kind == Kind::Live, |el| {
                el.child(
                    badge()
                        .right(px(6.))
                        .child(icon("live", px(12.), gpui::white())),
                )
            })
            .when(item.favorite, |el| {
                el.child(
                    badge()
                        .left(px(6.))
                        .child(icon("heart-fill", px(11.), gpui::white())),
                )
            });
        // A selected photo steps back inside an accent frame.
        let picture = if look.selected {
            picture
                .with_animation(
                    ElementId::NamedInteger("tile-select".into(), index as u64),
                    anim::ease(anim::FAST),
                    |el, t| el.inset(px(6. * t)),
                )
                .into_any_element()
        } else {
            picture.inset_0().into_any_element()
        };

        // The round mark in the corner: shows on hover, selects on click.
        let mark = div()
            .id(ElementId::NamedInteger("tile-mark".into(), index as u64))
            .absolute()
            .top(px(6.))
            .left(px(6.))
            .size(px(22.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_selected(index, cx);
                cx.stop_propagation();
            }))
            .map(|el| {
                if look.selected {
                    el.bg(theme::accent())
                        .child(icon("check", px(13.), gpui::white()))
                } else {
                    el.bg(theme::scrim(0.35))
                        .border_2()
                        .border_color(gpui::white().opacity(0.9))
                        .opacity(if look.selecting { 0.75 } else { 0. })
                        .group_hover(group.clone(), |el| el.opacity(1.))
                }
            });

        div()
            .id(ElementId::NamedInteger("tile".into(), index as u64))
            .group(group)
            .absolute()
            .rounded(theme::RADIUS_TILE)
            .cursor_pointer()
            .when(look.selected, |el| el.bg(theme::accent_soft()))
            .child(picture)
            .child(mark)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    this.press = Some((index, event.position));
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.focus_handle.focus(window);
                    let targets = this.targets_for(index);
                    this.open_menu(MenuKind::Items(targets), event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, event, window, cx| {
                this.tile_clicked(index, event, window, cx)
            }))
    }

    pub(super) fn render_scrubber(
        &mut self,
        layout: &Layout,
        track: Track,
        top: f32,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let scrubber_top = self.scrubber_top();
        let thumb = track.position(top);
        // Hairlines on whole device pixels, so none blur away to nothing.
        let snap = move |y: f32| (y * scale).round() / scale;
        let hairline = scale.round().max(1.) / scale;
        let active = self.scrub.dragging || self.scrub.hover.is_some();
        // The date follows the pointer when it's over the track, and the
        // scroll position otherwise.
        let pointer = self.scrub.hover.filter(|_| !self.scrub.dragging);
        let date_at = pointer.unwrap_or(thumb);
        let date = (active || self.scrub.scrolled.is_some())
            .then(|| layout.month_at(track.scroll_for(date_at) + 1.))
            .flatten()
            .map(|mark| format!("{} {}", layout::month_name(mark.month), mark.year));

        let years = scrubber::years(&layout.months, &track, 22.);
        // The year being shown stands out.
        let current = layout
            .month_at(track.scroll_for(date_at) + 1.)
            .map(|mark| mark.year);

        // While dragging, follow the pointer anywhere in the window: over
        // the header or the title bar it pins to the top.
        let dragging = self.scrub.dragging;
        let weak = cx.weak_entity();
        let follow = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                let on_move = weak.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        return;
                    }
                    let held = event.pressed_button == Some(MouseButton::Left);
                    on_move
                        .update(cx, |this, cx| {
                            if !this.scrub.dragging {
                                return;
                            }
                            if held {
                                this.scrub_to(event.position, cx);
                            } else {
                                this.end_press(cx);
                            }
                        })
                        .ok();
                });
                let on_up = weak.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() {
                        on_up.update(cx, |this, cx| this.end_press(cx)).ok();
                    }
                });
            },
        )
        .absolute()
        .size_0();

        div()
            .id("scrubber")
            .child(follow)
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(SCRUBBER_WIDTH))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.scrub.dragging = true;
                    this.scrub_to(event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some(length) = this.track.as_ref().map(|t| t.length) {
                    let y = f32::from(event.position.y - this.scroll.bounds().top())
                        - this.scrubber_top();
                    this.scrub.hover = Some(y.clamp(0., length));
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && !this.scrub.dragging {
                    this.scrub.hover = None;
                    cx.notify();
                }
            }))
            // A line where each year begins, and its name beside it where
            // there's room.
            .children(years.into_iter().map(move |year| {
                let line = snap(scrubber_top + year.position);
                let this_year = current == Some(year.year);
                div()
                    .absolute()
                    .right(px(SCRUBBER_RAIL))
                    .top(px(line - 8.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .when(year.named, |el| {
                        el.child(
                            div()
                                // Figures sit high in their line: down a
                                // touch, to center on the line beside them.
                                .relative()
                                .top(px(1.))
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .font_weight(if this_year {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if this_year {
                                    theme::text()
                                } else if active {
                                    theme::text_muted()
                                } else {
                                    theme::text_meta()
                                })
                                .child(year.year.to_string()),
                        )
                    })
                    .child(
                        div()
                            .w(px(if year.named { 8. } else { 5. }))
                            .h(px(hairline))
                            .bg(if year.named {
                                theme::text_meta()
                            } else {
                                theme::line()
                            }),
                    )
            }))
            .when_some(pointer, |el, y| {
                el.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .right(px(SCRUBBER_RAIL))
                        .top(px(snap(scrubber_top + y)))
                        .h(px(hairline))
                        .bg(theme::text_meta()),
                )
            })
            // Where the gallery is scrolled to: a pill on the rail.
            .child(
                div()
                    .absolute()
                    .right(px(SCRUBBER_RAIL - 4.))
                    .top(px(scrubber_top + thumb - 10.))
                    .w(px(3.))
                    .h(px(20.))
                    .rounded_full()
                    .bg(if active {
                        theme::accent_text()
                    } else {
                        theme::accent()
                    }),
            )
            .when_some(date, |el, date| {
                el.child(
                    div()
                        .absolute()
                        .right(px(SCRUBBER_WIDTH + 4.))
                        .top(px(scrubber_top + date_at - 15.))
                        .h(px(30.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(theme::popover())
                        .shadow_lg()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::text())
                        .whitespace_nowrap()
                        .child(date)
                        .with_animation("scrubber-date", anim::ease(anim::FAST), |el, t| {
                            el.opacity(t)
                        }),
                )
            })
    }
}
