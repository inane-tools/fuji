# Changelog

All notable changes to Fuji are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project
adheres to [Semantic Versioning](https://semver.org/).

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
