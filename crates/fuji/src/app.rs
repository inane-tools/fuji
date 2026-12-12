//! The main window: the title bar, which is also the navigation (Library,
//! Favorites and Collections as tabs, search, the account), then the page.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use fuji_icloud::{
    Account, Album, AuthClient, Memory, PhotosClient, PhotosError, SavedSession, SharedAlbum,
    SmartAlbum, UserAlbum,
};
use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use gpui::{
    AnimationExt as _, Bounds, Context, ElementId, Entity, Focusable, FontWeight, KeyBinding,
    Pixels, Point, SharedString, Subscription, Task, Window, actions, canvas, div, point,
    prelude::*, px,
};

use crate::anim::{self, Eased};
use crate::assets::icon;
use crate::collections::{self, Card};
use crate::device_search::DeviceSearch;
use crate::grid::{GridEvent, PhotoGrid};
use crate::input::TextInput;
use crate::login::{LoginEvent, LoginView};
use crate::pairing::{PairingCard, PairingEvent};
use crate::settings::{SettingsEvent, SettingsView};
use crate::{index, net, session_store, theme, thumbs, titlebar, ui};

/// How quickly the tab highlight follows the selection (per second).
const PILL_RATE: f32 = 18.;
/// Below this window width the tabs show icons only.
const TAB_LABELS_MIN_WIDTH: f32 = 1040.;
/// Narrower than this, the bar keeps only the mark on the left...
const BAR_TITLE_MIN_WIDTH: f32 = 700.;
/// The search field, one width at every window size.
const SEARCH_WIDTH: f32 = 128.;
/// The bar itself, measured so tab positions can be made relative to it.
const BAR_KEY: u64 = 999;
/// The strip holding the section tabs.
const TABS_KEY: u64 = 998;
/// The mark and title, and the search and account, either side of the tabs.
const LEFT_KEY: u64 = 997;
const RIGHT_KEY: u64 = 996;
const SEARCH_CONTEXT: &str = "SearchField";

actions!(fuji, [FocusSearch, CloseSearch]);

pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-f", FocusSearch, None),
        KeyBinding::new("escape", CloseSearch, Some(SEARCH_CONTEXT)),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Library,
    Favorites,
    /// The Collections page.
    Collections,
    /// Something opened from Collections, in the gallery.
    Collection(Collection),
    Settings,
}

/// What the Collections page offers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Collection {
    Videos,
    Smart(SmartAlbum),
    Hidden,
    RecentlyDeleted,
    /// A user album, by its place in `FujiApp::albums`.
    Album(usize),
    /// A shared album, by its place in `FujiApp::shared_albums`.
    Shared(usize),
    /// A memory, by its place in `FujiApp::memories`.
    Memory(usize),
}

impl Collection {
    fn key(self) -> u64 {
        match self {
            Collection::Videos => 10,
            Collection::Smart(smart) => {
                20 + SmartAlbum::ALL
                    .iter()
                    .position(|s| *s == smart)
                    .unwrap_or(0) as u64
            }
            Collection::Hidden => 40,
            Collection::RecentlyDeleted => 41,
            Collection::Album(i) => 1_000 + i as u64,
            Collection::Shared(i) => 100_000 + i as u64,
            Collection::Memory(i) => 200_000 + i as u64,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Collection::Videos => "videos",
            Collection::Smart(smart) => match smart {
                SmartAlbum::LivePhotos => "type-live",
                SmartAlbum::Portrait => "type-portrait",
                SmartAlbum::LongExposure => "type-long-exposure",
                SmartAlbum::Panoramas => "type-panoramas",
                SmartAlbum::TimeLapse => "type-time-lapse",
                SmartAlbum::SloMo => "type-slo-mo",
                SmartAlbum::Bursts => "type-bursts",
                SmartAlbum::Screenshots => "type-screenshots",
                SmartAlbum::Animated => "type-animated",
            },
            Collection::Hidden => "hidden",
            Collection::RecentlyDeleted => "deleted",
            Collection::Album(_) => "albums",
            Collection::Shared(_) => "shared-albums",
            Collection::Memory(_) => "memories",
        }
    }
}

impl Section {
    /// Icon name; the `-active` (filled) variant marks the selection.
    fn icon(self) -> &'static str {
        match self {
            Section::Library => "library",
            Section::Favorites => "favorites",
            Section::Collections | Section::Collection(_) => "collections",
            Section::Settings => "settings",
        }
    }

    /// Distinct per section, for element ids and animations.
    fn key(self) -> u64 {
        match self {
            Section::Library => 0,
            Section::Favorites => 1,
            Section::Collections => 2,
            Section::Settings => 5,
            Section::Collection(collection) => collection.key(),
        }
    }

    /// The bar entry that shows this section as selected.
    fn tab_key(self) -> u64 {
        match self {
            Section::Collection(_) => Section::Collections.key(),
            _ => self.key(),
        }
    }
}

// There is only ever one of these, so the size of `Main` costs nothing.
#[allow(clippy::large_enum_variant)]
enum Screen {
    /// Trying the saved session before showing anything else.
    Resuming,
    Login(Entity<LoginView>),
    Main {
        account: Account,
        /// `None` if iCloud Photos isn't available for the account.
        grid: Option<Entity<PhotoGrid>>,
        settings: Entity<SettingsView>,
        _subscriptions: Vec<Subscription>,
        /// Saves the session's cookies now and then, and when the app quits.
        _persist: (Task<()>, Subscription),
    },
}

pub struct FujiApp {
    screen: Screen,
    section: Section,
    /// The user's albums, on the Collections page.
    albums: Vec<UserAlbum>,
    /// Shared albums the user owns or joined.
    shared_albums: Vec<SharedAlbum>,
    /// Memories Photos made, newest first.
    memories: Vec<Memory>,
    /// All memories shown on the Collections page, not just the newest.
    memories_expanded: bool,
    /// How many memories show when expanded: more come in steps, as each
    /// card's cover is a decoded image held while it's on the page.
    memories_limit: usize,
    /// The Collections page's width, measured as drawn (0 until then).
    collections_width: Rc<std::cell::Cell<f32>>,
    /// The mark and title's width for each title, measured when it was
    /// last drawn, and the title drawn last frame: the bar keeps a title
    /// for as long as it fits.
    title_widths: HashMap<SharedString, Pixels>,
    title_drawn: Option<SharedString>,
    /// The bar is down to its mark: pages show their own names.
    bar_compact: bool,
    collections_scroll: gpui::ScrollHandle,
    /// Memories whose covers have been asked for, from the newest.
    memory_covers_asked: usize,
    /// Item counts for the Collections page, by album slug.
    counts: HashMap<String, usize>,
    /// Cover thumbnails for the Collections page, by album slug.
    covers: HashMap<String, Arc<Path>>,
    /// Their decoded images, bounded (GPUI's own cache never lets go).
    cover_cache: Entity<crate::image_cache::LruImageCache>,
    /// The library client and thumbnail folder, for loading Collections.
    photos: Option<(Arc<PhotosClient>, Arc<Path>)>,
    _collections_load: Option<Task<()>>,
    _memory_covers_load: Vec<Task<()>>,
    _memories_load: Option<Task<()>>,
    /// Album covers on their way (kept per call, so a reload doesn't
    /// cancel them).
    _cover_loads: Vec<Task<()>>,
    /// The memories are being read for the first time.
    memories_loading: bool,
    /// All the memories are being read ("Show All").
    memories_all_loading: bool,
    /// `memories` is all of them, not just the newest.
    memories_complete: bool,
    /// Albums whose cover is on its way, by slug.
    cover_loading: HashSet<String>,
    /// The account picture, once it's been found or fetched.
    avatar: Option<Arc<Path>>,
    /// Shown under the spinner while resuming, when there's something to do.
    resuming_note: Option<SharedString>,
    /// The Settings card for pairing with the iPhone (search).
    pairing: Option<Entity<PairingCard>>,
    /// The highlight behind the selected tab: its left edge and width,
    /// easing from tab to tab.
    pill_x: Eased,
    pill_width: Eased,
    pill_placed: bool,
    /// Where each bar entry was drawn last frame, by tab key.
    tab_bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
    /// The open account menu: its opening's serial and where it hangs (from
    /// its right corner).
    account_menu: Option<(u64, Point<Pixels>)>,
    menu_serial: u64,
    search: Entity<TextInput>,
    /// The query the gallery was last given.
    search_text: SharedString,
    _login_subscription: Option<Subscription>,
    _search: Subscription,
    /// Search by the paired iPhone, when fuji is paired with one.
    device_search: Option<Arc<DeviceSearch>>,
    /// The device search in flight; replaced (cancelled) by the next.
    _device_query: Option<Task<()>>,
}

impl FujiApp {
    pub fn new(saved: Option<SavedSession>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search", cx).compact("search").height(32.));
        let _search = cx.observe(&search, |this, input, cx| {
            let text = SharedString::from(input.read(cx).text().to_string());
            this.search_changed(text, cx);
        });
        // Follow Windows switching between light and dark.
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        let mut this = Self {
            screen: Screen::Resuming,
            section: Section::Library,
            albums: Vec::new(),
            shared_albums: Vec::new(),
            memories: Vec::new(),
            memories_expanded: false,
            memories_limit: 0,
            collections_width: Rc::default(),
            title_widths: HashMap::new(),
            title_drawn: None,
            bar_compact: false,
            collections_scroll: gpui::ScrollHandle::new(),
            memory_covers_asked: 0,
            counts: HashMap::new(),
            covers: HashMap::new(),
            // Covers are 168 px squares: decoded no bigger than that needs.
            cover_cache: cx.new(|cx| {
                let mut cache = crate::image_cache::LruImageCache::new(160, cx);
                // Twice the 168 px cover, for HiDPI.
                cache.set_max_height(336);
                cache.set_square(true);
                cache
            }),
            photos: None,
            _collections_load: None,
            _memory_covers_load: Vec::new(),
            _memories_load: None,
            _cover_loads: Vec::new(),
            memories_loading: false,
            memories_all_loading: false,
            memories_complete: false,
            cover_loading: HashSet::new(),
            avatar: None,
            resuming_note: None,
            pairing: None,
            pill_x: Eased::new(0.),
            pill_width: Eased::new(0.),
            pill_placed: false,
            tab_bounds: Rc::default(),
            account_menu: None,
            menu_serial: 0,
            search,
            search_text: SharedString::default(),
            _login_subscription: None,
            _search,
            device_search: None,
            _device_query: None,
        };
        match saved {
            Some(saved) if saved.session_token.is_some() => this.resume(saved, window, cx),
            Some(saved) => {
                let auth = Arc::new(AuthClient::from_saved(&saved));
                this.show_login(Some(saved.apple_id), auth, None, window, cx);
            }
            None => this.show_login(None, Arc::new(AuthClient::new()), None, window, cx),
        }
        this
    }

    fn resume(&mut self, saved: SavedSession, window: &mut Window, cx: &mut Context<Self>) {
        let auth = Arc::new(AuthClient::from_saved(&saved));
        let apple_id = saved.apple_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let task_auth = auth.clone();
            let result = cx
                .background_spawn(async move {
                    session_store::restore_cookies(&task_auth);
                    let account = task_auth.resume();
                    if account.is_ok() {
                        // Apple rotates tokens and cookies; keep the new ones.
                        session_store::persist(&task_auth);
                    }
                    account
                })
                .await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(account) => this.open_library(account, auth, window, cx),
                Err(err) => {
                    let notice = SharedString::from(err.to_string());
                    this.show_login(Some(apple_id), auth, Some(notice), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn show_login(
        &mut self,
        apple_id: Option<String>,
        auth: Arc<AuthClient>,
        notice: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let login = cx.new(|cx| LoginView::new(apple_id, auth.clone(), notice, window, cx));
        let login_auth = auth.clone();
        self._login_subscription = Some(cx.subscribe_in(
            &login,
            window,
            move |this, _, event, window, cx| match event {
                LoginEvent::SignedIn(account) => {
                    this.open_library(account.clone(), login_auth.clone(), window, cx)
                }
            },
        ));
        self.screen = Screen::Login(login);
        self.avatar = None;
        cx.notify();
    }

    /// Open the library. With Advanced Data Protection, first get access
    /// to it, which the user allows on their iPhone.
    fn open_library(
        &mut self,
        account: Account,
        auth: Arc<AuthClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !auth.needs_photos_access(&account) {
            self.show_main(account, auth, window, cx);
            return;
        }
        self._login_subscription = None;
        self.screen = Screen::Resuming;
        self.resuming_note = Some(
            "Your account uses Advanced Data Protection. On your iPhone, allow access to your iCloud data."
                .into(),
        );
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let task_auth = auth.clone();
            let task_account = account.clone();
            let result = cx
                .background_spawn(async move {
                    let result = task_auth.photos_access(&task_account, || {});
                    if result.is_ok() {
                        // Keep the access cookies for next time.
                        session_store::persist(&task_auth);
                    }
                    result
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.resuming_note = None;
                match result {
                    Ok(_) => this.show_main(account, auth, window, cx),
                    Err(err) => {
                        let notice = SharedString::from(err.to_string());
                        let apple_id = Some(account.apple_id.clone());
                        this.show_login(apple_id, auth, Some(notice), window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn show_main(
        &mut self,
        account: Account,
        auth: Arc<AuthClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._login_subscription = None;
        // The album lists are reloaded for this account.
        self.albums.clear();
        self.shared_albums.clear();
        self.memories.clear();
        self.counts.clear();
        self.covers.clear();
        self.cover_loading.clear();
        self._memories_load = None;
        self._memory_covers_load.clear();
        self._cover_loads.clear();
        self.memories_loading = false;
        self.memories_all_loading = false;
        self.memories_complete = false;
        self.memories_expanded = false;
        self.memories_limit = 0;
        self.memory_covers_asked = 0;
        if matches!(self.section, Section::Settings | Section::Collection(_)) {
            self.section = Section::Library;
        }
        let (album, title) = self
            .section_album(self.section)
            .unwrap_or((Album::All, "Library".into()));
        let client = PhotosClient::new(&auth, &account).ok().map(Arc::new);
        let grid = client
            .clone()
            .map(|client| cx.new(|cx| PhotoGrid::new(client, &account.dsid, album, title, cx)));
        self.photos = client
            .clone()
            .map(|client| (client, Arc::from(thumbs::cache_dir(&account.dsid))));
        if let Some(client) = client {
            self.load_albums(client, &account.dsid, cx);
        }
        let mut subscriptions = Vec::new();
        if let Some(grid) = &grid {
            let albums = self.albums.clone();
            grid.update(cx, |grid, cx| grid.set_user_albums(albums, cx));
            let apple_id = account.apple_id.clone();
            subscriptions.push(
                cx.subscribe_in(
                    grid,
                    window,
                    move |this, _, event, window, cx| match event {
                        GridEvent::Back => this.select(Section::Collections, window, cx),
                        GridEvent::SessionExpired => {
                            let saved = session_store::load().unwrap_or_default();
                            let auth = Arc::new(AuthClient::from_saved(&SavedSession {
                                session_token: None,
                                ..saved
                            }));
                            let notice = "Your iCloud session has expired. Sign in again.".into();
                            this.show_login(Some(apple_id.clone()), auth, Some(notice), window, cx);
                        }
                    },
                ),
            );
            grid.focus_handle(cx).focus(window);
            if crate::crash::crashed_last_time() {
                grid.update(cx, |grid, cx| {
                    let message =
                        "Fuji closed unexpectedly last time. What happened is in crash.log.";
                    let status = crate::ui::Status::Done {
                        message: message.into(),
                        reveal: crate::crash::log_path(),
                    };
                    grid.set_status(status, cx)
                });
            }
        }

        let name = display_name(&account);
        let cache_dirs = vec![
            thumbs::cache_dir(&account.dsid),
            thumbs::preview_dir(&account.dsid),
        ];
        let pairing = {
            let (auth, account) = (auth.clone(), account.clone());
            cx.new(|cx| PairingCard::new(auth, account, false, window, cx))
        };
        {
            let (account, auth) = (account.clone(), auth.clone());
            subscriptions.push(
                cx.subscribe(&pairing, move |this, _, event, cx| match event {
                    PairingEvent::Paired => this.start_device_search(&account, auth.clone(), cx),
                    PairingEvent::Unpaired => {
                        this.device_search = None;
                        this._device_query = None;
                        this.with_grid(cx, |grid, cx| grid.set_device_pending(None, cx));
                    }
                }),
            );
        }
        self.pairing = Some(pairing.clone());
        let settings = cx.new(|cx| {
            SettingsView::new(
                name.into(),
                account.apple_id.clone().into(),
                cache_dirs,
                pairing,
                cx,
            )
        });
        subscriptions.push(
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event, window, cx| match event {
                    SettingsEvent::SignOut => this.sign_out(window, cx),
                    SettingsEvent::CacheCleared => {
                        if let Screen::Main {
                            grid: Some(grid), ..
                        } = &this.screen
                        {
                            grid.update(cx, |grid, cx| grid.cache_cleared(cx));
                        }
                    }
                },
            ),
        );

        self.load_avatar(&account, auth.clone(), cx);
        self.start_device_search(&account, auth.clone(), cx);
        self.search_text = SharedString::default();
        self.search.update(cx, |search, cx| search.clear(cx));
        // The new pages start without their own titles: let the bar decide.
        self.bar_compact = false;
        self.screen = Screen::Main {
            account,
            grid,
            settings,
            _subscriptions: subscriptions,
            _persist: keep_session_saved(auth, cx),
        };
        cx.notify();
    }

    /// Show the account picture: the copy kept from last time at once, then
    /// the current one from iCloud.
    fn load_avatar(&mut self, account: &Account, auth: Arc<AuthClient>, cx: &mut Context<Self>) {
        let dir = thumbs::account_dir(&account.dsid);
        let account = account.clone();
        cx.spawn(async move |this, cx| {
            let find_dir = dir.clone();
            let kept = cx
                .background_spawn(async move {
                    ["avatar.jpg", "avatar.png"]
                        .iter()
                        .map(|name| find_dir.join(name))
                        .find(|path| path.exists())
                })
                .await;
            let had_one = kept.is_some();
            if let Some(path) = kept {
                this.update(cx, |this, cx| this.set_avatar(path.into(), cx))
                    .ok();
            }
            let fetched = net::run(move || {
                let bytes = fuji_icloud::account_picture(&auth, &account)?;
                let name = if crate::export::is_jpeg(&bytes) {
                    "avatar.jpg"
                } else if bytes.starts_with(b"\x89PNG") {
                    "avatar.png"
                } else {
                    return None;
                };
                std::fs::create_dir_all(&dir).ok()?;
                let path = dir.join(name);
                // Leave an unchanged picture alone, so the one on screen stays valid.
                if std::fs::read(&path).is_ok_and(|old| old == bytes) {
                    return None;
                }
                std::fs::write(&path, bytes).ok()?;
                Some(path)
            })
            .await
            .flatten();
            // A changed picture replaces a shown one on the next launch
            // (images are cached by path); a first one shows right away.
            if let Some(path) = fetched
                && !had_one
            {
                this.update(cx, |this, cx| this.set_avatar(path.into(), cx))
                    .ok();
            }
        })
        .detach();
    }

    fn set_avatar(&mut self, path: Arc<Path>, cx: &mut Context<Self>) {
        if let Screen::Main { settings, .. } = &self.screen {
            settings.update(cx, |settings, cx| {
                settings.set_picture(Some(path.clone()), cx)
            });
        }
        self.avatar = Some(path);
        cx.notify();
    }

    /// What a collection shows in the gallery.
    fn collection_album(&self, collection: Collection) -> Option<Album> {
        Some(match collection {
            Collection::Videos => Album::Videos,
            Collection::Smart(smart) => Album::Smart(smart),
            Collection::Hidden => Album::Hidden,
            Collection::RecentlyDeleted => Album::RecentlyDeleted,
            Collection::Album(i) => self.albums.get(i)?.album(),
            Collection::Shared(i) => self.shared_albums.get(i)?.album(),
            Collection::Memory(i) => Album::Memory(self.memories.get(i)?.id.clone()),
        })
    }

    /// What a section shows in the gallery, and its heading; `None` for
    /// pages that aren't the gallery.
    fn section_album(&self, section: Section) -> Option<(Album, SharedString)> {
        let album = match section {
            Section::Library => Album::All,
            Section::Favorites => Album::Favorites,
            Section::Collection(collection) => self.collection_album(collection)?,
            Section::Collections | Section::Settings => return None,
        };
        Some((album, self.label(section)))
    }

    fn label(&self, section: Section) -> SharedString {
        match section {
            Section::Library => "Library".into(),
            Section::Favorites => "Favorites".into(),
            Section::Collections => "Collections".into(),
            Section::Settings => "Settings".into(),
            Section::Collection(collection) => match collection {
                Collection::Videos => "Videos".into(),
                Collection::Smart(smart) => smart.title().into(),
                Collection::Hidden => "Hidden".into(),
                Collection::RecentlyDeleted => "Recently Deleted".into(),
                Collection::Album(i) => self
                    .albums
                    .get(i)
                    .map(|a| SharedString::from(a.name.clone()))
                    .unwrap_or_default(),
                Collection::Shared(i) => self
                    .shared_albums
                    .get(i)
                    .map(|a| SharedString::from(a.name.clone()))
                    .unwrap_or_default(),
                Collection::Memory(i) => self
                    .memories
                    .get(i)
                    .map(|m| SharedString::from(m.title.clone()))
                    .unwrap_or_default(),
            },
        }
    }

    /// The albums kept from last time at once, then the current list.
    fn load_albums(&mut self, client: Arc<PhotosClient>, dsid: &str, cx: &mut Context<Self>) {
        let path = index::albums_path(&thumbs::account_dir(dsid));
        cx.spawn(async move |this, cx| {
            let kept_path = path.clone();
            let kept = cx
                .background_spawn(async move { index::load_albums(&kept_path) })
                .await;
            if let Some(albums) = kept {
                this.update(cx, |this, cx| this.set_albums(albums, cx)).ok();
            }
            let fetched = net::run(move || {
                let albums = client.albums()?;
                index::save_albums(&path, &albums);
                Ok::<_, PhotosError>(albums)
            })
            .await;
            match fetched {
                Some(Ok(albums)) => {
                    this.update(cx, |this, cx| this.set_albums(albums, cx)).ok();
                }
                // The gallery reports an expired session; the list just stays.
                Some(Err(err)) if std::env::var_os("FUJI_DEBUG").is_some() => {
                    eprintln!("[fuji] couldn't list albums: {err}");
                }
                _ => {}
            }
        })
        .detach();
    }

    /// Replace the album list, keeping the selected album selected if it's
    /// still there (and following a rename).
    fn set_albums(&mut self, albums: Vec<UserAlbum>, cx: &mut Context<Self>) {
        if let Screen::Main {
            grid: Some(grid), ..
        } = &self.screen
        {
            let albums = albums.clone();
            grid.update(cx, |grid, cx| grid.set_user_albums(albums, cx));
        }
        if albums == self.albums {
            return;
        }
        let selected = match self.section {
            Section::Collection(Collection::Album(i)) => self.albums.get(i).map(|a| a.id.clone()),
            _ => None,
        };
        self.albums = albums;
        if let Some(id) = selected {
            let section = match self.albums.iter().position(|a| a.id == id) {
                Some(i) => Section::Collection(Collection::Album(i)),
                None => Section::Collections,
            };
            self.section = section;
            self.show_section_in_grid(section, cx);
        }
        cx.notify();
    }

    /// Point the gallery at what `section` shows, if it's a gallery section.
    fn show_section_in_grid(&self, section: Section, cx: &mut Context<Self>) -> bool {
        if let (
            Some((album, title)),
            Screen::Main {
                grid: Some(grid), ..
            },
        ) = (self.section_album(section), &self.screen)
        {
            let back = matches!(section, Section::Collection(_));
            grid.update(cx, |grid, cx| {
                grid.set_back(back, cx);
                grid.set_album(album, title, cx);
            });
            return true;
        }
        false
    }

    /// Count what the Collections page shows and find covers for it.
    /// Memories load on their own, as their list is slow to read.
    fn load_collections(&mut self, cx: &mut Context<Self>) {
        let Some((client, _)) = self.photos.clone() else {
            return;
        };
        self.load_memories(self.memories_expanded, cx);
        // The albums are known already: their covers needn't wait for the
        // counts and shared albums below.
        let albums = self.albums.clone();
        self.load_album_covers(albums.iter().map(UserAlbum::album).collect(), cx);
        self._collections_load = Some(cx.spawn(async move |this, cx| {
            let list_client = client.clone();
            let listed_albums = albums.clone();
            let listed = net::run(move || {
                let albums = listed_albums;
                let shared = list_client.shared_albums().unwrap_or_default();
                let mut wanted: Vec<Album> =
                    vec![Album::Videos, Album::Hidden, Album::RecentlyDeleted];
                wanted.extend(SmartAlbum::ALL.iter().map(|s| Album::Smart(*s)));
                wanted.extend(albums.iter().map(UserAlbum::album));
                let ids: Vec<String> = wanted.iter().filter_map(Album::count_id).collect();
                let found: HashMap<String, usize> = list_client
                    .index_counts(&ids)
                    .map(|c| c.into_iter().collect())
                    .unwrap_or_default();
                let mut counts: HashMap<String, usize> = wanted
                    .iter()
                    .filter_map(|album| {
                        let n = *found.get(&album.count_id()?)?;
                        Some((index::album_slug(album), n))
                    })
                    .collect();
                for album in &shared {
                    if let Ok(n) = list_client.count(&album.album()) {
                        counts.insert(index::album_slug(&album.album()), n);
                    }
                }
                (shared, counts)
            })
            .await;
            let Some((shared, counts)) = listed else {
                return;
            };
            // Covers for what isn't empty. Hidden and Recently Deleted show
            // no preview, as in Photos.
            let mut covered: Vec<Album> = counts
                .iter()
                .filter(|(slug, n)| {
                    **n > 0 && !matches!(slug.as_str(), "hidden" | "recently-deleted")
                })
                .filter_map(|(slug, _)| {
                    let album = match slug.as_str() {
                        "videos" => Album::Videos,
                        _ => SmartAlbum::ALL
                            .iter()
                            .map(|s| Album::Smart(*s))
                            .chain(albums.iter().map(UserAlbum::album))
                            .chain(shared.iter().map(SharedAlbum::album))
                            .find(|a| index::album_slug(a) == *slug)?,
                    };
                    Some(album)
                })
                .collect();
            covered.sort_by_key(index::album_slug);
            this.update(cx, |this, cx| {
                if this.shared_albums != shared {
                    this.shared_albums = shared;
                }
                // Memories' counts come with their list.
                this.counts.retain(|slug, _| slug.starts_with("memory-"));
                this.counts.extend(counts);
                this.load_album_covers(covered, cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Covers for `albums` that don't have one and aren't on their way:
    /// each its first photo, all at once (the network pool limits how many
    /// run), shown as it arrives.
    fn load_album_covers(&mut self, albums: Vec<Album>, cx: &mut Context<Self>) {
        let Some((client, thumb_dir)) = self.photos.clone() else {
            return;
        };
        let albums: Vec<Album> = albums
            .into_iter()
            .filter(|a| {
                let slug = index::album_slug(a);
                !self.covers.contains_key(&slug) && !self.cover_loading.contains(&slug)
            })
            .collect();
        if albums.is_empty() {
            return;
        }
        cover_debug(&format!("loading {} album covers", albums.len()));
        self.cover_loading
            .extend(albums.iter().map(index::album_slug));
        let task = cx.spawn(async move |this, cx| {
            let mut pending = FuturesUnordered::new();
            for album in albums {
                let (client, dir) = (client.clone(), thumb_dir.clone());
                let slug = index::album_slug(&album);
                pending.push(net::run(move || {
                    let path = (|| {
                        let first = match client.fetch(&album, 0, 1) {
                            Ok(page) => match page.into_iter().next() {
                                Some(first) => first,
                                None => return cover_failed(&slug, "first page empty"),
                            },
                            Err(err) => return cover_failed(&slug, &format!("fetch: {err}")),
                        };
                        let Some(thumb) = first.thumbnail.as_ref() else {
                            return cover_failed(&slug, "first photo has no thumbnail");
                        };
                        match thumbs::ensure(&client, &dir, &first.id, thumb) {
                            Ok(path) => Some(path),
                            Err(err) => cover_failed(&slug, &format!("download: {err}")),
                        }
                    })();
                    (slug, path)
                }));
            }
            while let Some(done) = pending.next().await {
                if let Some((slug, path)) = done {
                    this.update(cx, |this, cx| this.cover_loaded(slug, path, cx))
                        .ok();
                }
            }
        });
        self._cover_loads.push(task);
    }

    /// The memories, newest first, and their covers: only the newest few
    /// unless `all` (reading them all takes a while with many memories).
    fn load_memories(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some((client, _)) = self.photos.clone() else {
            return;
        };
        // A newer ask for all of them replaces one for the newest.
        if self._memories_load.is_some() && (!all || self.memories_all_loading) {
            return;
        }
        // Skeletons only the first time: later, the old list stays up
        // while it's read again.
        self.memories_loading = self.memories.is_empty();
        self.memories_all_loading = all;
        let started = std::time::Instant::now();
        self._memories_load = Some(cx.spawn(async move |this, cx| {
            let memories = net::run(move || {
                if all {
                    client.memories()
                } else {
                    client.newest_memories(NEWEST_MEMORIES)
                }
            })
            .await;
            this.update(cx, |this, cx| {
                this._memories_load = None;
                this.memories_loading = false;
                this.memories_all_loading = false;
                match memories {
                    Some(Ok(memories)) => {
                        cover_debug(&format!(
                            "{} memories listed in {:?}{}",
                            memories.len(),
                            started.elapsed(),
                            if all { " (all)" } else { " (newest)" }
                        ));
                        // The newest again, and still the start of the
                        // whole list we have: keep the whole list.
                        let unchanged = !all
                            && this.memories_complete
                            && this.memories.iter().zip(&memories).all(|(a, b)| a == b);
                        if !unchanged {
                            this.counts.retain(|slug, _| !slug.starts_with("memory-"));
                            for memory in &memories {
                                this.counts.insert(
                                    index::album_slug(&Album::Memory(memory.id.clone())),
                                    memory.assets.len(),
                                );
                            }
                            if this.memories != memories {
                                this.memories = memories;
                                this.memory_covers_asked = 0;
                            }
                            this.memories_complete = all;
                        }
                        if all && !this.memories_expanded {
                            this.memories_expanded = true;
                            this.memories_limit = this.memory_step();
                        }
                        this.load_memory_covers(cx);
                    }
                    Some(Err(err)) => cover_debug(&format!("memories: {err}")),
                    None => {}
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// How many memory cards the page shows.
    fn memories_shown(&self) -> usize {
        let limit = if self.memories_expanded {
            self.memories_limit
        } else {
            // A row, or two if a row is short.
            let columns = self.collection_columns();
            if columns <= 4 { columns * 2 } else { columns }
        };
        self.memories.len().min(limit)
    }

    /// Cards in a row of the Collections page.
    fn collection_columns(&self) -> usize {
        let width = self.collections_width.get() - 2. * theme::PAGE_PADDING;
        if width <= 0. {
            return 5;
        }
        let (card, gap) = collections::CARD_SPACING;
        (((width + gap) / (card + gap)).floor() as usize).max(1)
    }

    /// Memories each "Show More" adds: 20 rows.
    fn memory_step(&self) -> usize {
        self.collection_columns() * 20
    }

    /// "Show All" / "Show Fewer": all of them are read the first time.
    fn toggle_memories(&mut self, cx: &mut Context<Self>) {
        if self.memories_all_loading {
            return;
        }
        if !self.memories_expanded && !self.memories_complete {
            self.load_memories(true, cx);
        } else {
            self.memories_expanded = !self.memories_expanded;
            self.memories_limit = self.memory_step();
            self.load_memory_covers(cx);
        }
        cx.notify();
    }

    /// A cover arrived, or won't (`None`).
    fn cover_loaded(&mut self, slug: String, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.cover_loading.remove(&slug);
        if let Some(path) = path {
            cover_debug(&format!("{slug}: ready"));
            self.covers.insert(slug, path.into());
        }
        cx.notify();
    }

    /// Covers for the memories the page shows (the newest few, or all when
    /// expanded) that don't have one yet: their key photos, looked up a
    /// page at a time, newest first.
    fn load_memory_covers(&mut self, cx: &mut Context<Self>) {
        let Some((client, thumb_dir)) = self.photos.clone() else {
            return;
        };
        let shown = self.memories_shown();
        let wanted: Vec<(String, String)> = self.memories[..shown]
            .iter()
            .filter_map(|m| {
                let slug = index::album_slug(&Album::Memory(m.id.clone()));
                if self.covers.contains_key(&slug) || self.cover_loading.contains(&slug) {
                    return None;
                }
                Some((slug, m.key_asset.clone()?))
            })
            .collect();
        self.memory_covers_asked = shown;
        if wanted.is_empty() {
            return;
        }
        cover_debug(&format!("loading {} memory covers", wanted.len()));
        self.cover_loading
            .extend(wanted.iter().map(|(slug, _)| slug.clone()));
        // Kept per call, so expanding doesn't cancel the newest ones.
        let task = cx.spawn(async move |this, cx| {
            for page in wanted.chunks(MEMORY_COVER_PAGE) {
                let names: Vec<String> = page.iter().map(|(_, key)| key.clone()).collect();
                let lookup_client = client.clone();
                let assets = net::run(move || lookup_client.assets(&names)).await;
                let assets: HashMap<String, fuji_icloud::Asset> = match assets {
                    Some(Ok(assets)) => assets.into_iter().map(|a| (a.id.0.clone(), a)).collect(),
                    Some(Err(err)) => {
                        cover_debug(&format!("memory key photos: {err}"));
                        HashMap::new()
                    }
                    None => HashMap::new(),
                };
                let mut pending = FuturesUnordered::new();
                for (slug, key) in page {
                    let (client, dir, slug) = (client.clone(), thumb_dir.clone(), slug.clone());
                    let asset = assets.get(key).cloned();
                    pending.push(net::run(move || {
                        let path = (|| {
                            let Some(asset) = asset else {
                                return cover_failed(&slug, "key photo not found");
                            };
                            let Some(thumb) = asset.thumbnail.as_ref() else {
                                return cover_failed(&slug, "key photo has no thumbnail");
                            };
                            match thumbs::ensure(&client, &dir, &asset.id, thumb) {
                                Ok(path) => Some(path),
                                Err(err) => cover_failed(&slug, &format!("download: {err}")),
                            }
                        })();
                        (slug, path)
                    }));
                }
                while let Some(done) = pending.next().await {
                    if let Some((slug, path)) = done {
                        this.update(cx, |this, cx| this.cover_loaded(slug, path, cx))
                            .ok();
                    }
                }
            }
        });
        self._memory_covers_load.push(task);
    }

    fn select(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.section = section;
        self.account_menu = None;
        if section == Section::Collections {
            self.load_collections(cx);
        }
        if self.show_section_in_grid(section, cx)
            && let Screen::Main {
                grid: Some(grid), ..
            } = &self.screen
        {
            grid.focus_handle(cx).focus(window);
        }
        if section == Section::Settings
            && let Screen::Main { settings, .. } = &self.screen
        {
            settings.update(cx, |settings, cx| settings.measure_cache(cx));
        }
        cx.notify();
    }

    /// The top bar's upload button: pick files, and watch them arrive in
    /// the gallery (from a page without one, the library).
    fn upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.section, Section::Collections | Section::Settings) {
            self.select(Section::Library, window, cx);
        }
        if let Screen::Main {
            grid: Some(grid), ..
        } = &self.screen
        {
            grid.update(cx, |grid, cx| grid.pick_uploads(window, cx));
        }
    }

    fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Main { account, .. } = &self.screen else {
            return;
        };
        let apple_id = account.apple_id.clone();
        // Keep the trust token so signing back in on this machine skips the code.
        let saved = session_store::load().unwrap_or_default();
        cx.background_spawn(async {
            session_store::sign_out();
            // And Apple's cookies in the sign-in window.
            crate::web_signin::forget();
        })
        .detach();
        let auth = Arc::new(AuthClient::from_saved(&SavedSession {
            session_token: None,
            ..saved
        }));
        self.show_login(Some(apple_id), auth, None, window, cx);
    }

    // ---- Search ---------------------------------------------------------------

    fn search_changed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        if text == self.search_text {
            return;
        }
        self.search_text = text.clone();
        // Searching from a page that isn't the gallery searches the library.
        if self.section_album(self.section).is_none() {
            self.section = Section::Library;
            self.show_section_in_grid(Section::Library, cx);
        }
        if let Screen::Main {
            grid: Some(grid), ..
        } = &self.screen
        {
            grid.update(cx, |grid, cx| grid.set_search(&text, cx));
        }
        self.ask_device(text, cx);
        cx.notify();
    }

    fn with_grid(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut PhotoGrid, &mut Context<PhotoGrid>),
    ) {
        if let Screen::Main {
            grid: Some(grid), ..
        } = &self.screen
        {
            grid.update(cx, f);
        }
    }

    /// If fuji is paired with a device, let it search too (Skybridge).
    fn start_device_search(
        &mut self,
        account: &Account,
        auth: Arc<AuthClient>,
        cx: &mut Context<Self>,
    ) {
        self.device_search = None;
        let (dsid, apple_id) = (account.dsid.clone(), account.apple_id.clone());
        cx.spawn(async move |this, cx| {
            let search = cx
                .background_spawn(async move {
                    let pairing = session_store::load_pairing()?;
                    DeviceSearch::start(auth, dsid, apple_id, pairing.key)
                })
                .await;
            this.update(cx, |this, cx| {
                let paired = search.is_some();
                this.device_search = search.map(Arc::new);
                if let Some(card) = this.pairing.clone() {
                    card.update(cx, |card, cx| card.set_paired(paired, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Ask the paired device to search for `text`, once typing pauses; its
    /// results replace fuji's own when they come.
    fn ask_device(&mut self, text: SharedString, cx: &mut Context<Self>) {
        let Some(search) = self.device_search.clone() else {
            return;
        };
        if text.trim().is_empty() {
            self._device_query = None;
            self.with_grid(cx, |grid, cx| grid.set_device_pending(None, cx));
            return;
        }
        self._device_query = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(350))
                .await;
            // Say a device is on it, by name once known.
            let asking = SharedString::from(
                search
                    .device_name()
                    .unwrap_or_else(|| "your iPhone".to_string()),
            );
            this.update(cx, |this, cx| {
                this.with_grid(cx, |grid, cx| grid.set_device_pending(Some(asking), cx))
            })
            .ok();
            let result = search.search(text.trim().to_string()).await;
            this.update(cx, |this, cx| {
                if this.search_text != text {
                    return;
                }
                match result {
                    Ok(found) => {
                        let provider = SharedString::from(found.provider);
                        this.with_grid(cx, |grid, cx| {
                            grid.set_device_results(&text, found.ids, provider, found.capped, cx)
                        });
                    }
                    Err(err) => {
                        if std::env::var_os("FUJI_DEBUG").is_some() {
                            eprintln!("device search: {err}");
                        }
                        let message = SharedString::from(device_search_failure(&err.to_string()));
                        this.with_grid(cx, |grid, cx| {
                            grid.set_device_pending(None, cx);
                            grid.set_status(ui::Status::Failed(message), cx);
                        });
                    }
                }
            })
            .ok();
        }));
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, Screen::Main { .. }) {
            self.search.focus_handle(cx).focus(window);
        }
    }

    /// Escape in the field: clear it, then give the gallery the keyboard.
    fn close_search(&mut self, _: &CloseSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.clear(cx));
        if let Screen::Main {
            grid: Some(grid), ..
        } = &self.screen
        {
            grid.focus_handle(cx).focus(window);
        }
    }

    // ---- The bar ----------------------------------------------------------------

    fn open_account_menu(&mut self, cx: &mut Context<Self>) {
        if self.account_menu.take().is_some() {
            cx.notify();
            return;
        }
        let at = self
            .tab_bounds
            .borrow()
            .get(&Section::Settings.tab_key())
            .map(|b| {
                point(
                    b.origin.x + b.size.width,
                    b.origin.y + b.size.height + px(6.),
                )
            })
            .unwrap_or_else(|| point(px(800.), titlebar::HEIGHT));
        self.menu_serial += 1;
        self.account_menu = Some((self.menu_serial, at));
        cx.notify();
    }

    /// Settings, scrolled to the updates in its About card.
    fn show_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select(Section::Settings, window, cx);
        if let Screen::Main { settings, .. } = &self.screen {
            settings.read(cx).show_updates();
        }
    }

    /// The account's picture and name (then any update waiting), Settings
    /// and Log Out.
    fn render_account_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (serial, at) = self.account_menu?;
        let Screen::Main { account, .. } = &self.screen else {
            return None;
        };
        let name = display_name(account);
        // Lined up with the items below: the same inset, and a rule spaced
        // like the menu's own separators.
        let header = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(8.))
                    .child(ui::avatar(self.avatar.clone(), &name, px(32.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(17.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .truncate()
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(15.))
                                    .text_color(theme::text_meta())
                                    .truncate()
                                    .child(account.apple_id.clone()),
                            ),
                    ),
            )
            .child(div().h(px(1.)).mx(px(10.)).my(px(5.)).bg(theme::line()))
            .into_any_element();
        let this = cx.entity().downgrade();
        let (to_updates, to_settings, to_sign_out, on_dismiss) =
            (this.clone(), this.clone(), this.clone(), this);
        let mut items = Vec::new();
        if let Some(label) = crate::updater::pending_label(cx) {
            items.push(
                ui::MenuItem::new("update", label, move |window, cx| {
                    to_updates
                        .update(cx, |this, cx| this.show_updates(window, cx))
                        .ok();
                })
                .tint(theme::update()),
            );
        }
        let to_upload = to_settings.clone();
        items.extend([
            ui::MenuItem::new("upload", "Upload Photos and Videos", move |window, cx| {
                to_upload
                    .update(cx, |this, cx| this.upload(window, cx))
                    .ok();
            }),
            ui::MenuItem::new("settings", "Settings", move |window, cx| {
                to_settings
                    .update(cx, |this, cx| this.select(Section::Settings, window, cx))
                    .ok();
            }),
            ui::MenuItem::new("sign-out", "Log Out", move |window, cx| {
                to_sign_out
                    .update(cx, |this, cx| this.sign_out(window, cx))
                    .ok();
            }),
        ]);
        Some(ui::popup_menu(
            serial,
            at,
            gpui::Corner::TopRight,
            Some(header),
            items,
            move |_, cx| {
                on_dismiss
                    .update(cx, |this, cx| {
                        this.account_menu = None;
                        cx.notify();
                    })
                    .ok();
            },
        ))
    }

    /// Something in the bar that remembers where it was drawn, so the
    /// highlight can find it.
    fn measured(&self, key: u64) -> impl IntoElement + use<> {
        let store = self.tab_bounds.clone();
        canvas(
            move |bounds, window, _| {
                let changed = store.borrow_mut().insert(key, bounds) != Some(bounds);
                if changed {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        // Pinned to the corner: without an inset, an absolute child starts
        // after the padding, which shifted every tab by its padding.
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// A tab: icon, label (when there's room), and for the Albums menu a caret.
    fn tab(
        &self,
        key: u64,
        icon_name: &'static str,
        label: Option<SharedString>,
        active: bool,
        caret: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let glyph = if active {
            format!("{icon_name}-active")
        } else {
            icon_name.to_string()
        };
        div()
            .id(ElementId::NamedInteger("tab".into(), key))
            .relative()
            .occlude()
            .h(px(26.))
            .flex_none()
            .px(px(if label.is_some() { 10. } else { 7. }))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .map(|el| {
                if active {
                    el.text_color(theme::text())
                } else {
                    el.text_color(theme::text_muted())
                        .hover(|el| el.bg(theme::hover()).text_color(theme::text()))
                }
            })
            .child(self.measured(key))
            .child(icon(
                &glyph,
                px(16.),
                if active {
                    theme::accent_text()
                } else {
                    theme::text_meta()
                },
            ))
            .when_some(label, |el, label| {
                el.child(div().max_w(px(160.)).truncate().child(label))
            })
            .when(caret, |el| {
                el.child(icon("caret-down", px(11.), theme::text_meta()))
            })
    }

    /// The title bar: the mark, a tab per section (albums in a menu),
    /// search, settings and the account, then the window buttons. Before
    /// sign-in only the mark and the buttons.
    fn render_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let main = matches!(self.screen, Screen::Main { .. });
        let width = f32::from(window.viewport_size().width);
        let wide = width >= TAB_LABELS_MIN_WIDTH;

        // The highlight eases to wherever the selected entry was drawn.
        let selected = self
            .tab_bounds
            .borrow()
            .get(&self.section.tab_key())
            .copied();
        let bar = self.tab_bounds.borrow().get(&BAR_KEY).copied();
        let pill = match (main, selected, bar) {
            (true, Some(bounds), Some(bar)) => {
                // Relative to the bar, which is where the highlight is drawn.
                let x = f32::from(bounds.origin.x - bar.origin.x);
                let w = f32::from(bounds.size.width);
                if self.pill_placed {
                    self.pill_x.set(x);
                    self.pill_width.set(w);
                } else {
                    self.pill_x.jump(x);
                    self.pill_width.jump(w);
                    self.pill_placed = true;
                }
                if self.pill_x.tick(PILL_RATE, 0.3) | self.pill_width.tick(PILL_RATE, 0.3) {
                    window.request_animation_frame();
                }
                Some(
                    div()
                        .absolute()
                        .left(px(self.pill_x.get()))
                        .top(bounds.origin.y - bar.origin.y)
                        .w(px(self.pill_width.get()))
                        .h(bounds.size.height)
                        .rounded(theme::RADIUS_CONTROL)
                        .bg(theme::accent_soft()),
                )
            }
            _ => None,
        };

        // The page's name by the mark, as the window's title, and under it
        // how many items the library or favorites hold.
        // An open photo is named by its file, an open collection by its
        // album; either way the mark turns into the way back.
        let main_grid = match &self.screen {
            Screen::Main {
                grid: Some(grid), ..
            } => Some(grid.clone()),
            _ => None,
        };
        let viewing = main_grid
            .as_ref()
            .and_then(|grid| grid.read(cx).viewer_heading(cx));
        let opened = match (&main_grid, self.section) {
            (_, _) if viewing.is_some() => viewing
                .as_ref()
                .map(|(name, _)| SharedString::from(name.clone())),
            (Some(grid), Section::Collection(_)) => Some(grid.read(cx).title()),
            _ => None,
        };
        let label = opened.clone().unwrap_or_else(|| self.label(self.section));
        let bounds = self.tab_bounds.clone();
        let measured = move |key| bounds.borrow().get(&key).copied();
        // What last frame's title took, now it's measured.
        if let (Some(drawn), Some(left)) = (self.title_drawn.take(), measured(LEFT_KEY)) {
            // Every photo opened has its own title: keep the cache small.
            if self.title_widths.len() >= 64 && !self.title_widths.contains_key(&drawn) {
                self.title_widths.clear();
            }
            self.title_widths.insert(drawn, left.size.width);
        }
        // The title stays while it fits beside the tabs, before the search.
        let fits = match (measured(LEFT_KEY), measured(RIGHT_KEY), measured(TABS_KEY)) {
            (Some(left), Some(right), Some(tabs)) => {
                let wide = self.title_widths.get(&label).copied().unwrap_or(px(190.));
                left.origin.x + wide + px(8.) + tabs.size.width + px(8.) <= right.origin.x
            }
            _ => width >= BAR_TITLE_MIN_WIDTH,
        };
        let title = (main && fits).then_some(label);
        self.title_drawn = title.clone();
        let count = match (&self.screen, self.section) {
            (
                Screen::Main {
                    grid: Some(grid), ..
                },
                Section::Library | Section::Favorites | Section::Collection(_),
            ) => Some(grid.read(cx).count_label()),
            _ => None,
        };
        let count = match &viewing {
            Some((_, when)) => Some(Some(when.clone())),
            None => count,
        };
        let back_from_photo = viewing.is_some();
        let left_controls = titlebar::controls(titlebar::Side::Left, window, cx);
        let right_controls = titlebar::controls(titlebar::Side::Right, window, cx);
        // At its narrowest the bar is one evenly spaced row: mark and tabs
        // at the left, search and account at the right.
        let compact = title.is_none();
        // Without room in the bar, the page names itself.
        if self.bar_compact != compact {
            self.bar_compact = compact;
            if let Screen::Main { grid, settings, .. } = &self.screen {
                let (grid, settings) = (grid.clone(), settings.clone());
                if let Some(grid) = grid {
                    grid.update(cx, |grid, cx| grid.set_title_in_page(compact, cx));
                }
                settings.update(cx, |settings, cx| settings.set_title_in_page(compact, cx));
            }
        }
        let brand = titlebar::drag_area()
            .relative()
            .flex_none()
            .gap(px(10.))
            .when(left_controls.is_none(), |el| el.pl(px(12.)))
            .when(!compact, |el| el.pr(px(12.)))
            .map(|el| {
                if opened.is_none() {
                    return el.child(titlebar::brand());
                }
                // In a collection the mark makes way for the way back.
                el.child(
                    div()
                        .id("bar-back")
                        .occlude()
                        .size(px(30.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .bg(theme::panel())
                        .cursor_pointer()
                        .hover(|el| el.bg(theme::hover()))
                        .tooltip(ui::tooltip(if back_from_photo {
                            "Back (Esc)"
                        } else {
                            "Collections"
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if back_from_photo {
                                if let Screen::Main {
                                    grid: Some(grid), ..
                                } = &this.screen
                                {
                                    let grid = grid.clone();
                                    grid.update(cx, |grid, cx| grid.back_from_viewer(cx));
                                }
                            } else {
                                this.select(Section::Collections, window, cx)
                            }
                        }))
                        .child(icon("previous", px(16.), theme::text())),
                )
            })
            .child(self.measured(LEFT_KEY))
            .children(title.map(|title| {
                div()
                    .flex()
                    .flex_col()
                    // A photo's long file name stops short of the tabs.
                    .min_w_0()
                    .max_w(px(300.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(21.))
                            .line_height(px(24.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text())
                            .child(title),
                    )
                    // Its line is kept while the count loads, so the title
                    // doesn't hop when switching pages.
                    .children(count.map(|count| {
                        div()
                            .h(px(14.))
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text_meta())
                            .child(count.unwrap_or_default())
                    }))
            }));

        // Library, Collections and Favorites in one rounded strip. Its fill
        // is drawn behind the highlight, where the strip was measured.
        let strip = self.tab_bounds.borrow().get(&TABS_KEY).copied();
        let strip_fill = match (main, strip, bar) {
            (true, Some(strip), Some(bar)) => Some(
                div()
                    .absolute()
                    .left(strip.origin.x - bar.origin.x)
                    .top(strip.origin.y - bar.origin.y)
                    .w(strip.size.width)
                    .h(strip.size.height)
                    .rounded(theme::RADIUS_CONTROL)
                    .bg(theme::panel()),
            ),
            _ => None,
        };
        let tabs = main.then(|| {
            let mut tabs = div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(2.))
                .p(px(3.))
                .rounded(theme::RADIUS_CONTROL)
                .child(self.measured(TABS_KEY));
            for section in [Section::Library, Section::Collections, Section::Favorites] {
                let active = self.section.tab_key() == section.key();
                tabs = tabs.child(
                    self.tab(
                        section.key(),
                        section.icon(),
                        wide.then(|| self.label(section)),
                        active,
                        false,
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select(section, window, cx)),
                    ),
                );
            }
            titlebar::drag_area().flex_none().child(tabs)
        });
        // The strip stays put from page to page: centered in the bar, and
        // only pushed aside when the window is too narrow for that.
        let measured = |key| self.tab_bounds.borrow().get(&key).copied();
        let tabs_x = match (bar, strip) {
            (Some(bar), Some(strip)) => {
                let centered = (bar.size.width - strip.size.width) / 2.;
                let after_left = measured(LEFT_KEY).map(|b| b.right() - bar.origin.x + px(8.));
                let before_right = measured(RIGHT_KEY)
                    .map(|b| b.origin.x - bar.origin.x - px(8.) - strip.size.width);
                // With only the mark on the left, the strip sits beside it.
                let mut x = if compact {
                    after_left.unwrap_or(centered)
                } else {
                    centered
                };
                if let Some(max) = before_right {
                    x = x.min(max);
                }
                if let Some(min) = after_left {
                    x = x.max(min);
                }
                Some(x)
            }
            _ => None,
        };

        // A newer version waiting: a ring and a badge on the account picture.
        let update = crate::updater::pending_label(cx);
        let right = main.then(|| {
            let (name, avatar) = match &self.screen {
                Screen::Main { account, .. } => (display_name(account), self.avatar.clone()),
                _ => (String::new(), None),
            };
            titlebar::drag_area()
                .relative()
                .flex_none()
                .gap(px(6.))
                .child(self.measured(RIGHT_KEY))
                .when(right_controls.is_none(), |el| el.pr(px(12.)))
                .when(right_controls.is_some(), |el| el.pr(px(8.)))
                .child(
                    div()
                        .occlude()
                        .key_context(SEARCH_CONTEXT)
                        .on_action(cx.listener(Self::close_search))
                        .w(px(SEARCH_WIDTH))
                        .child(self.search.clone()),
                )
                .child(
                    div()
                        .id("account")
                        .relative()
                        .occlude()
                        .size(px(32.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|el| el.opacity(0.85))
                        .on_click(cx.listener(|this, _, _, cx| this.open_account_menu(cx)))
                        .tooltip(ui::tooltip(match &update {
                            Some(label) => format!("{name} \u{00b7} {label}"),
                            None => name.clone(),
                        }))
                        .child(self.measured(Section::Settings.tab_key()))
                        .child(
                            div()
                                .rounded_full()
                                .when(update.is_some(), |el| {
                                    el.border_2().border_color(theme::update())
                                })
                                .child(ui::avatar(
                                    avatar,
                                    &name,
                                    px(if update.is_some() { 28. } else { 32. }),
                                )),
                        )
                        .when(update.is_some(), |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .right(px(-2.))
                                    .bottom(px(-2.))
                                    .size(px(13.))
                                    .rounded_full()
                                    .bg(theme::surface())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(crate::assets::icon("update", px(11.), theme::update())),
                            )
                        }),
                )
        });

        let radius = titlebar::corner_radius(window);
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(titlebar::HEIGHT)
            .w_full()
            .bg(theme::surface())
            .rounded_t(radius)
            .child(self.measured(BAR_KEY))
            .children(strip_fill)
            .children(pill)
            .children(left_controls)
            .child(brand)
            .when(compact, |el| el.gap(px(6.)))
            .when(!compact, |el| el.child(titlebar::drag_area().flex_1()))
            .children(tabs.map(|tabs| {
                if compact {
                    return div().flex_none().child(tabs);
                }
                // Placed once measured (the first frame, unseen).
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .left(tabs_x.unwrap_or_default())
                    .when(tabs_x.is_none(), |el| el.invisible())
                    .child(tabs)
            }))
            // The room left over, between the tabs and the search.
            .when(compact, |el| el.child(titlebar::drag_area().flex_1()))
            .children(right)
            .children(right_controls)
    }
}

impl Render for FujiApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.render_page(window, cx);
        titlebar::frame(page, window, cx)
    }
}

impl FujiApp {
    /// Everything in the window, inside its frame.
    fn render_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        // The page got wider (or more memories showed): covers for them.
        if self.section == Section::Collections && self.memories_shown() > self.memory_covers_asked
        {
            self.load_memory_covers(cx);
        }
        // Light or dark, and the accent, before anything is drawn.
        let system_light = matches!(
            window.appearance(),
            gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
        );
        crate::settings::Settings::get(cx).apply_theme(system_light);
        // One font and base color for every screen. The bar is drawn on
        // every system: where the system draws the title bar, it's a
        // toolbar under it.
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(theme::FONT)
            .bg(theme::surface())
            .rounded(titlebar::corner_radius(window))
            .text_color(theme::text())
            .on_action(cx.listener(Self::focus_search));
        let main = matches!(self.screen, Screen::Main { .. });
        let root = root
            .when(titlebar::CUSTOM || main, |el| {
                el.child(self.render_bar(window, cx))
            })
            .children(self.render_account_menu(cx));
        let body = div().flex_1().min_h_0();

        let (grid, settings) = match &self.screen {
            Screen::Resuming => {
                return root.child(body.child(resuming(self.resuming_note.clone())));
            }
            Screen::Login(login) => return root.child(body.child(login.clone())),
            Screen::Main { grid, settings, .. } => (grid.clone(), settings.clone()),
        };

        let message = |text: String| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme::text_muted())
                .child(text)
        };
        let is_gallery = self.section_album(self.section).is_some();
        let content = match (self.section, is_gallery, grid) {
            (Section::Settings, _, _) => div().size_full().child(settings),
            (Section::Collections, _, _) => self
                .render_collections(cx)
                .image_cache(self.cover_cache.clone()),
            (_, true, Some(grid)) => div().size_full().child(grid),
            (_, true, None) => message(PhotosError::NotAvailable.to_string()),
            (_, false, _) => message(format!(
                "{} aren't available in Fuji yet.",
                self.label(self.section)
            )),
        };
        // Pages that aren't the gallery fade in; the gallery fades itself
        // per album.
        let content = if is_gallery {
            content.into_any_element()
        } else {
            content
                .with_animation(
                    ElementId::NamedInteger("section".into(), self.section.key()),
                    anim::ease(anim::NORMAL),
                    |el, t| el.opacity(t),
                )
                .into_any_element()
        };

        root.child(body.child(div().size_full().child(content).with_animation(
            "main-fade-in",
            anim::ease(anim::NORMAL),
            |el, t| el.opacity(t),
        )))
    }

    /// Albums, shared albums, media types and utilities, as cards.
    fn render_collections(&self, cx: &mut Context<Self>) -> gpui::Div {
        collections::fit(
            self.collections_width.get() - 2. * theme::PAGE_PADDING,
            self.collection_columns(),
        );
        // Room for every cover on the page: GPUI loads images for cards out
        // of view too, and evicting one in the frame that draws it crashes.
        let cards = self.memories_shown()
            + self.albums.len()
            + self.shared_albums.len()
            + SmartAlbum::ALL.len()
            + 8;
        self.cover_cache.update(cx, |cache, _| {
            cache.set_capacity((cards + COVER_SPARE).max(160))
        });
        let card = |this: &Self, collection: Collection, cx: &mut Context<Self>| {
            let album = this.collection_album(collection);
            let slug = album.as_ref().map(index::album_slug).unwrap_or_default();
            collections::card(
                Card {
                    key: collection.key(),
                    title: this.label(Section::Collection(collection)),
                    count: this.counts.get(&slug).copied(),
                    subtitle: match collection {
                        Collection::Memory(i) => this
                            .memories
                            .get(i)
                            .map(|m| SharedString::from(m.subtitle.clone()))
                            .filter(|s| !s.is_empty()),
                        _ => None,
                    },
                    cover: this.covers.get(&slug).cloned(),
                    loading: this.cover_loading.contains(&slug),
                    icon: collection.icon(),
                    badge: matches!(collection, Collection::Videos | Collection::Smart(_)),
                },
                cx.listener(move |this, _, window, cx| {
                    this.select(Section::Collection(collection), window, cx)
                }),
            )
        };
        // Its name is in the bar.
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .when(self.bar_compact, |el| {
                el.child(collections::page_title("Collections").mb(px(-16.)))
            });
        if self.memories_loading && self.memories.is_empty() {
            let columns = self.collection_columns();
            let skeletons = if columns <= 4 { columns * 2 } else { columns };
            let cards = (0..skeletons as u64)
                .map(collections::skeleton_card)
                .collect();
            page = page.child(collections::section("Memories", cards));
        } else if !self.memories.is_empty() {
            let shown = self.memories_shown();
            let cards = (0..shown)
                .map(|i| card(self, Collection::Memory(i), cx))
                .collect();
            let more = !self.memories_complete || self.memories.len() > shown;
            let toggle = more.then(|| {
                if self.memories_all_loading {
                    return div()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child(ui::loading_status(
                            "memories-all-loading",
                            "Loading\u{2026}",
                            theme::text_muted(),
                        ))
                        .into_any_element();
                }
                let label = if self.memories_expanded {
                    "Show Fewer".to_string()
                } else if self.memories_complete {
                    format!("Show All ({})", self.memories.len())
                } else {
                    "Show All".to_string()
                };
                ui::text_button(
                    "memories-all",
                    None,
                    label,
                    cx.listener(|this, _, _, cx| this.toggle_memories(cx)),
                )
                .into_any_element()
            });
            page = page.child(collections::section_with("Memories", toggle, cards));
            let left = self.memories.len() - shown;
            if self.memories_expanded && left > 0 {
                page = page.child(
                    div().mt(px(-12.)).child(
                        ui::link(
                            "memories-more",
                            format!("Show More ({} left)", collections::group_digits(left)),
                            cx.listener(|this, _, _, cx| {
                                this.memories_limit += this.memory_step();
                                this.load_memory_covers(cx);
                                cx.notify();
                            }),
                        )
                        .text_size(px(13.)),
                    ),
                );
            }
        }
        if !self.albums.is_empty() {
            let cards = (0..self.albums.len())
                .map(|i| card(self, Collection::Album(i), cx))
                .collect();
            page = page.child(collections::section("Albums", cards));
        }
        if !self.shared_albums.is_empty() {
            let cards = (0..self.shared_albums.len())
                .map(|i| card(self, Collection::Shared(i), cx))
                .collect();
            page = page.child(collections::section("Shared Albums", cards));
        }
        // Media types the library has any of (all of them until counted).
        let counted = !self.counts.is_empty();
        let media: Vec<Collection> = std::iter::once(Collection::Videos)
            .chain(SmartAlbum::ALL.iter().map(|s| Collection::Smart(*s)))
            .filter(|c| {
                let slug = self
                    .collection_album(*c)
                    .map(|a| index::album_slug(&a))
                    .unwrap_or_default();
                !counted || self.counts.get(&slug).is_some_and(|n| *n > 0)
            })
            .collect();
        let cards = media.into_iter().map(|c| card(self, c, cx)).collect();
        page = page.child(collections::section("Media Types", cards));
        let cards = [Collection::Hidden, Collection::RecentlyDeleted]
            .into_iter()
            .map(|c| card(self, c, cx))
            .collect();
        page = page.child(collections::section("Utilities", cards));

        let width = self.collections_width.clone();
        div()
            .relative()
            .size_full()
            .child(
                canvas(
                    move |bounds, window, _| {
                        let w = f32::from(bounds.size.width);
                        if (width.get() - w).abs() > 0.5 {
                            width.set(w);
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .id("collections")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.collections_scroll)
                    .bg(theme::surface())
                    .child(page.px(px(theme::PAGE_PADDING)).pt(px(10.)).pb(px(40.))),
            )
            .child(ui::scrollbar(
                "collections-scrollbar",
                self.collections_scroll.clone(),
            ))
    }
}

fn display_name(account: &Account) -> String {
    if account.full_name.is_empty() {
        account.apple_id.clone()
    } else {
        account.full_name.clone()
    }
}

/// iCloud refreshes its cookies as the app talks to it; save them every few
/// minutes and on quit so the next launch can continue this session.
fn keep_session_saved(
    auth: Arc<AuthClient>,
    cx: &mut Context<FujiApp>,
) -> (Task<()>, Subscription) {
    const EVERY: Duration = Duration::from_secs(5 * 60);
    let periodic_auth = auth.clone();
    let periodic = cx.spawn(async move |_, cx| {
        loop {
            cx.background_executor().timer(EVERY).await;
            let auth = periodic_auth.clone();
            cx.background_spawn(async move { session_store::persist(&auth) })
                .await;
        }
    });
    let on_quit = cx.on_app_quit(move |_, cx| {
        let auth = auth.clone();
        cx.background_spawn(async move { session_store::persist(&auth) })
    });
    (periodic, on_quit)
}

fn resuming(note: Option<SharedString>) -> impl IntoElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme::text_muted())
        .text_sm()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .child(ui::spinner("resuming", px(22.), theme::text_muted()))
                .child("Signing in\u{2026}")
                .when_some(note, |el, note| {
                    el.child(
                        div()
                            .max_w(px(360.))
                            .text_center()
                            .text_color(theme::text())
                            .child(note),
                    )
                }),
        )
}

fn cover_debug(message: &str) {
    if std::env::var_os("FUJI_DEBUG").is_some() {
        eprintln!("covers: {message}");
    }
}

/// Log why an album's cover couldn't be loaded (FUJI_DEBUG), and give up on it.
fn cover_failed<T>(slug: &str, why: &str) -> Option<T> {
    cover_debug(&format!("{slug}: {why}"));
    None
}

/// Memories read before "Show All": enough for a row on a wide screen.
const NEWEST_MEMORIES: usize = 24;
/// Covers kept beyond those on the page, for going back and forth.
const COVER_SPARE: usize = 40;
/// Memories' key photos looked up per request when loading their covers.
const MEMORY_COVER_PAGE: usize = 50;

/// What to say when searching with the iPhone failed.
fn device_search_failure(err: &str) -> String {
    // Apple's identity service refusing to register a browser: since
    // December 2026 it does so for icloud.com too.
    if err.contains("IDS register status Some(6003)") {
        "Apple isn't letting Fuji search with your iPhone right now (icloud.com can't either). \
         Showing Fuji's own results."
            .into()
    } else {
        format!("Couldn't search with your iPhone. {err}")
    }
}

#[cfg(test)]
mod tests {
    use super::device_search_failure;

    #[test]
    fn apple_refusing_device_search_is_said_plainly() {
        let said = device_search_failure("IDS register status Some(6003): SED:3:VEN-PROD:x:EM");
        assert!(said.starts_with("Apple isn't letting Fuji"));
        assert!(!said.contains("SED"));
        let other = device_search_failure("timed out");
        assert_eq!(other, "Couldn't search with your iPhone. timed out");
    }
}
