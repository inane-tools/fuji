# Changelog

All notable changes to Fuji are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project
adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Changed

- Sign in opens Apple's own sign-in page in a window (WebView2 on Windows,
  WebKitGTK on Linux): since December 11 Apple turns away sign-ins that
  don't come from a browser, with "503". Two-factor codes, passkeys and
  security keys work there as in a browser. Fuji's own password form is
  still there, behind a link. The Flatpak moves to the GNOME runtime, which
  has WebKitGTK; the AppImage uses the system's (libwebkit2gtk-4.1).

### Fixed

- A debug-build crash on the sign-in screen (a hover style set twice).
- When Apple refuses to let Fuji search with the iPhone (since December it
  refuses icloud.com too), Fuji says so plainly instead of showing Apple's
  error code.

## [1.1.1] — 2026-12-12

Gaifū Kaisei.

### Fixed

- Signing in to Apple's push service could fail about one time in 128: the
  connection's signature wasn't always encoded the strict way.

## [1.1.0] — 2026-12-12

Gaifū Kaisei.

### Added

- Deleting for good from Recently Deleted, for one item or a selection.
- Window buttons on Linux, placed as GNOME's button layout or KDE's KWin
  settings put them (left, right or both) and drawn in Adwaita or Breeze
  style; a Settings switch hides window buttons on every system.
- The page's item count, or the search's result count, under its name in the
  title bar.
- The month at the top stays named at the top of the gallery as you scroll.

### Changed

- A new design: a slimmer title bar with the page's name, a centered tab
  strip and the search and account at the right; Upload moved into the
  account menu. Narrow windows keep an even row, down to 480 px wide.
- A new app icon and the Onest typeface.
- The library is grouped by month, without day headers.
- The timeline scrubber shows every year, newest at the top and oldest at the
  bottom, each with a line and room by how much it holds.
- An open album's name and count are in the title bar, where the mark
  becomes a back button; Collections lines up with the library's margins
  and its Show All is a button.
- Albums not in date order, such as Recently Deleted, show without month
  headers.
- The viewer's name, date and back button are in the title bar; its actions
  float in a pill that shows when the pointer moves. In a window too narrow
  for the bar to name a page, the page (or the photo) names itself.
- While the window is being resized the rows stretch, and re-flow once it
  rests, instead of photos jumping between rows at every step.
- Rounder menus, tooltips and notices, and a tidier account menu.
- Settings uses the new inane.tools mark and its pink for the About card;
  the Bluesky link is gone.

### Fixed

- Loading stopped at "iCloud is still preparing your library" for accounts
  whose indexing state never reports finished.
- The bottom of Settings (the About card) couldn't be scrolled into view.
- The window couldn't be resized from its top edge on Windows.
- Searching showed a second header with the page's name.

## [1.0.1] — 2026-12-01

Kanagawa-oki. All by [profi248](https://github.com/profi248).

### Added

- Sign-in with a security key (FIDO/WebAuthn): through Windows' WebAuthn, or
  over USB on Linux (the Flatpak now has device access for this).
- Advanced Data Protection support.
- An iPhone search section at the top of Settings, with the pairing's status
  and a way to pair by hand when sign-in didn't.
- Add to Album in the viewer and for selected photos, with a shortcut and a
  one-click add or remove for the album used last; a favorite button for
  selections.

### Changed

- The library index loads on its own pool with more requests in flight, so a
  large library indexes several times faster and the first thumbnails come
  sooner.
- The viewer loads pictures with less blocking and preloads nearby ones;
  large albums load faster.
- Collections loads only the Memories in view at first, with a loading
  indicator, so it opens quickly and album covers aren't held up.

### Fixed

- Clicking the viewer's top bar buttons also switched the photo.
- iPhone search messages for accounts whose first email address isn't the
  Apple Account.
- Album covers without rounded corners, a misaligned Show all for Memories,
  and Collections without a scrollbar.

## [1.0.0] — 2026-11-27

Kanagawa-oki.

### Added

- The library as a justified mosaic under month and day headers, with a zoom
  slider (and Ctrl+scroll), a timeline scrubber and a cached index that opens
  instantly and refreshes in the background.
- Memories, albums, shared albums, media types (Videos, Live Photos, Portrait,
  Panoramas, Slo-mo, Screenshots and more), Hidden and Recently Deleted.
- A viewer with zoom and pan, video playback with sound, a filmstrip, Live
  Photo motion and an info panel (camera, lens, exposure, location, the app
  that saved it).
- Search by date, type, favorites or file name as you type, and through a
  paired iPhone's on-device index.
- Copy, download originals, drag out, and upload by button, drop or paste.
  Favorite, and delete with a few seconds to undo. Changes from other devices
  show up within seconds.
- Sign-in with an Apple Account and device approval; tokens and keys kept in
  the system's credential store.
- Light and dark mode, Windows' accent color or Apple's blue, and a custom
  title bar.
- An updater: Fuji checks GitHub for new releases, verifies their signature,
  and installs them when you choose (Windows and AppImage). A Windows
  installer, a Linux AppImage and a Linux Flatpak.
