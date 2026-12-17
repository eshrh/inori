extern crate mpd;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::error::Error;
use std::sync::Arc;
//use mpd::error::Result;
use mpd::{Song, Status};
use nucleo_matcher::{Matcher, Utf32String};
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::widgets::*;
use tokio::time::Instant;
mod impl_album_song;
mod impl_artiststate;
mod impl_library;
mod impl_queue;
mod impl_searchinput;
mod impl_searchstate;
pub mod proto;
pub mod title_alias;
use crate::config::Config;
use crate::matching::{rank, Job, Matched, Target};
use crate::model::proto::*;
use crate::model::title_alias::{
    AliasMaps, JsonTitleAliasStore, NoopTitleAliasStore, TitleAliasStore,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Library,
    Queue,
}

impl Screen {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "library" | "Library" => Some(Screen::Library),
            "queue" | "Queue" => Some(Screen::Queue),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum State {
    Searching,
    Running,
    Done,
}

#[derive(Debug)]
pub struct AlbumData {
    pub expanded: bool,
    pub name: String,
    pub alias: Option<String>,
    pub alias_variants: Vec<String>,
    pub tracks: Vec<Song>,
}

#[derive(Debug)]
pub enum ItemRef<'a> {
    Album(&'a AlbumData),
    Song(&'a Song),
}

#[derive(Debug)]
pub struct TrackSelItem<'a> {
    pub item: ItemRef<'a>,
    pub rank: Option<usize>,
}

pub struct ArtistData {
    pub name: String,
    pub fetched: bool,
    pub sort_names: Vec<String>,
    pub albums: Vec<AlbumData>,
    pub track_sel_state: TableState,
    pub search: Filter,
}

pub enum LibActiveSelector {
    ArtistSelector,
    TrackSelector,
}

pub struct FilterCache {
    pub query: String,
    pub order: Vec<usize>,
    pub indices: Vec<Vec<u32>>,
    pub ranks: Vec<Option<usize>>,
    pub utfstrings_cache: Option<Arc<[Utf32String]>>,
}

pub struct Filter {
    pub active: bool,
    pub query: String,
    pub cache: FilterCache,
    query_cursor: Option<usize>, // None follows the end of the query.
    query_offset: usize,
}

pub struct FilteredView<T> {
    pub filter: Filter,
    pub items: Vec<T>,
}

impl<T> FilteredView<T> {
    pub fn new() -> Self {
        Self {
            filter: Filter::new(),
            items: Vec::new(),
        }
    }

    pub fn replace_items(&mut self, items: Vec<T>) {
        self.items = items;
        self.filter.reset_cache();
    }
}

#[derive(Clone)]
pub struct InfoEntry {
    pub file: String,
    pub artist: String,
    pub artist_sort: Option<String>,
    pub album: Option<String>,
    pub title: Option<String>,
    pub album_alias: Option<String>,
    pub album_alias_variants: Vec<String>,
    pub title_alias: Option<String>,
    pub title_alias_variants: Vec<String>,
}
pub struct GlobalSearchState {
    pub entries: FilteredView<InfoEntry>,
    pub loaded: bool,
    pub results_state: ListState,
}

pub struct LibraryState {
    pub artists: FilteredView<ArtistData>,
    pub loaded: bool,
    pub pending_jump: Option<InfoEntry>,
    pub global_search: GlobalSearchState,
    pub active: LibActiveSelector,
    pub artist_state: ListState,
}

pub struct QueueSelector {
    pub songs: FilteredView<Song>,
    pub state: TableState,
    pub aliases: AliasMaps,
}

pub struct VolumeFeedback {
    pub volume: i8,
    pub change: Ordering,
    pub expires_at: Instant,
}

pub struct Model {
    pub state: State,
    pub error: Option<String>,
    pub status: Status,
    pub volume_feedback: Option<VolumeFeedback>,
    pub screen: Screen,
    pub previous_screen: Screen,
    pub library: LibraryState,
    pub queue: QueueSelector,
    pub currentsong: Option<Song>,
    pub matcher: nucleo_matcher::Matcher,
    pub config: Config,
    pub parse_state: Vec<KeyEvent>,
    pub frame_size: Rect,
    pub title_alias_store: Box<dyn TitleAliasStore>,
    pub aliases: AliasMaps,
}

impl Model {
    pub fn new(frame_size: Rect) -> Result<Self> {
        let config = Config::default().try_read_config()?;
        let title_alias_store: Box<dyn TitleAliasStore> =
            JsonTitleAliasStore::from_default_path()
                .map(|store| Box::new(store) as Box<dyn TitleAliasStore>)
                .unwrap_or_else(|| Box::new(NoopTitleAliasStore));
        let aliases = title_alias_store.load_all()?;

        let mut queue = QueueSelector::new();
        queue.set_aliases(&aliases);

        Ok(Model {
            state: State::Running,
            error: None,
            status: Status::default(),
            volume_feedback: None,
            screen: config.screens.first().cloned().unwrap_or(Screen::Library),
            previous_screen: config
                .screens
                .last()
                .cloned()
                .unwrap_or(Screen::Queue),
            library: LibraryState::new(),
            queue,
            currentsong: None,
            matcher: {
                let mut default_config = nucleo_matcher::Config::DEFAULT;
                default_config.prefer_prefix = config.nucleo_prefer_prefix;
                Matcher::new(default_config)
            },
            config,
            parse_state: Vec::new(),
            frame_size,
            title_alias_store,
            aliases,
        })
    }

    pub fn switch_screen(&mut self, screen: Screen) {
        if self.screen != screen {
            self.previous_screen = std::mem::replace(&mut self.screen, screen);
        }
        self.state = State::Running;
        self.library.global_search.entries.filter.set_off();
    }

    pub fn reload_aliases(&mut self) -> Result<()> {
        let aliases = self.title_alias_store.load_all()?;
        if self.aliases == aliases {
            return Ok(());
        }
        self.aliases = aliases;
        self.queue.set_aliases(&self.aliases);
        self.queue.replace_songs(
            self.queue.songs.items.clone(),
            &mut self.matcher,
            self.frame_size.height.into(),
        );
        for artist in &mut self.library.artists.items {
            artist.set_aliases(&self.aliases, &mut self.matcher);
        }
        self.library.global_search.loaded = false;
        Ok(())
    }

    pub fn pending_search(&self) -> Option<Job> {
        let top_k = Some(self.frame_size.height.into());
        match self.screen {
            Screen::Queue => {
                self.queue.songs.filter.pending_search(Target::Queue, top_k)
            }
            Screen::Library => {
                if self.library.global_search.entries.filter.active {
                    self.library
                        .global_search
                        .entries
                        .filter
                        .pending_search(Target::Global, top_k)
                } else {
                    match self.library.active {
                        LibActiveSelector::ArtistSelector => self
                            .library
                            .artists
                            .filter
                            .pending_search(Target::Artists, top_k),
                        LibActiveSelector::TrackSelector => {
                            let artist = self.library.selected_item()?;
                            artist.search.pending_search(
                                Target::Tracks(artist.name.clone()),
                                None,
                            )
                        }
                    }
                }
            }
        }
    }

    pub fn complete_pending_search(&mut self) {
        let Some(job) = self.pending_search() else {
            return;
        };
        let matches = rank(
            &job.query,
            &job.haystacks,
            &mut self.matcher,
            job.top_k,
            || false,
        )
        .unwrap();
        self.apply_match(Matched {
            target: job.target,
            query: job.query,
            haystacks: job.haystacks,
            matches,
        });
    }

    pub fn apply_match(&mut self, matched: Matched) -> bool {
        let filter = match &matched.target {
            Target::Global => {
                Some(&mut self.library.global_search.entries.filter)
            }
            Target::Artists => Some(&mut self.library.artists.filter),
            Target::Queue => Some(&mut self.queue.songs.filter),
            Target::Tracks(name) => self
                .library
                .artists
                .items
                .iter_mut()
                .find(|artist| artist.name == *name)
                .map(|artist| &mut artist.search),
        };
        let Some(filter) = filter else {
            return false;
        };
        if !filter.active
            || filter.query != matched.query
            || filter.cache.query == matched.query
            || !filter.cache.utfstrings_cache.as_ref().is_some_and(
                |haystacks| Arc::ptr_eq(haystacks, &matched.haystacks),
            )
        {
            return false;
        }
        filter.cache.apply(matched.query, matched.matches);
        match matched.target {
            Target::Global => self.finish_global_search(),
            Target::Artists => self.library.watch_oob(),
            Target::Queue => self.queue.watch_oob(),
            Target::Tracks(name) => {
                if let Some(artist) = self
                    .library
                    .artists
                    .items
                    .iter_mut()
                    .find(|artist| artist.name == name)
                {
                    artist.apply_search_matches();
                }
            }
        }
        true
    }

    pub fn finish_global_search(&mut self) {
        let filter = &self.library.global_search.entries.filter;
        if !filter.active || filter.cache.query != filter.query {
            return;
        }
        self.library.global_search.watch_oob();
        self.library.global_search.init();
        if let Some(target) =
            self.library.global_search.selected_item().cloned()
        {
            self.jump_to(target);
        }
    }

    pub fn apply_global_search_contents(&mut self, songs: Vec<Song>) {
        let selected = self.library.global_search.selected_item().cloned();
        let selected_index = self.library.global_search.selected();
        let mut entries = Vec::new();
        let mut seen_artists: HashSet<(String, Option<String>)> =
            HashSet::new();
        let mut seen_albums: HashSet<(String, Option<String>, String)> =
            HashSet::new();
        for song in songs {
            let artist = song
                .tags
                .iter()
                .find_map(|(k, v)| (k == "AlbumArtist").then(|| v.clone()))
                .or(song.artist.clone());
            let Some(artist) = artist else {
                continue;
            };
            let artist_sort = song
                .tags
                .iter()
                .find_map(|(k, v)| (k == "AlbumArtistSort").then(|| v.clone()));
            let album = song
                .tags
                .iter()
                .find_map(|(k, v)| (k == "Album").then(|| v.clone()));
            let album_alias_ref = self.aliases.album_ref_for_song(&song);
            let (album_alias, album_alias_variants) = album_alias_ref
                .map(|r| {
                    let (alias, variants) = r.to_owned();
                    (Some(alias), variants)
                })
                .unwrap_or((None, Vec::new()));
            let title_alias_ref = self.aliases.title_ref_for_path(&song.file);
            let (title_alias, title_alias_variants) = title_alias_ref
                .map(|r| {
                    let (alias, variants) = r.to_owned();
                    (Some(alias), variants)
                })
                .unwrap_or((None, Vec::new()));

            let artist_key = (artist.clone(), artist_sort.clone());
            if seen_artists.insert(artist_key) {
                entries.push(InfoEntry {
                    file: String::new(),
                    artist: artist.clone(),
                    artist_sort: artist_sort.clone(),
                    album: None,
                    title: None,
                    album_alias: None,
                    album_alias_variants: Vec::new(),
                    title_alias: None,
                    title_alias_variants: Vec::new(),
                });
            }

            if let Some(album_name) = album.clone() {
                let album_key =
                    (artist.clone(), artist_sort.clone(), album_name.clone());
                if seen_albums.insert(album_key) {
                    entries.push(InfoEntry {
                        file: String::new(),
                        artist: artist.clone(),
                        artist_sort: artist_sort.clone(),
                        album: Some(album_name),
                        title: None,
                        album_alias: album_alias.clone(),
                        album_alias_variants: album_alias_variants.clone(),
                        title_alias: None,
                        title_alias_variants: Vec::new(),
                    });
                }
            }

            let ie = InfoEntry {
                file: song.file.clone(),
                artist,
                artist_sort,
                album,
                album_alias,
                album_alias_variants,
                title: song.title.clone(),
                title_alias,
                title_alias_variants,
            };
            if !ie.is_redundant() {
                entries.push(ie);
            }
        }
        self.library.global_search.entries.replace_items(entries);
        self.library.global_search.loaded = true;
        let haystacks = self.library.global_search.build_utfstrings_cache();
        self.library
            .global_search
            .entries
            .filter
            .cache
            .utfstrings_cache = haystacks.map(Into::into);
        if self.library.global_search.entries.filter.active {
            self.library.global_search.update_filter_cache(
                &mut self.matcher,
                Some(self.frame_size.height.into()),
            );
        }
        let selected = selected.and_then(|target| {
            let index =
                self.library.global_search.entries.items.iter().position(
                    |entry| {
                        entry.file == target.file
                            && entry.artist == target.artist
                            && entry.artist_sort == target.artist_sort
                            && entry.album == target.album
                            && entry.title == target.title
                    },
                )?;
            self.library.global_search.storage_to_display(index)
        });
        let selected = selected.or_else(|| {
            let len = self.library.global_search.display_len();
            selected_index
                .filter(|_| len != 0)
                .map(|index| index.min(len - 1))
        });
        self.library.global_search.set_selected(selected);
        self.library.global_search.init();
        self.finish_global_search();
    }

    pub fn jump_to(&mut self, target: InfoEntry) {
        // order: albumartist albumartistsort album title
        self.library.pending_jump = None;
        if !self.library.loaded {
            self.library.pending_jump = Some(target);
            return;
        }
        let artist_idx = (0..self.library.display_len()).find(|&i| {
            self.library
                .display_get(i)
                .is_some_and(|artist| artist.name == target.artist)
        });
        self.library.artist_state.set_selected(artist_idx);
        if artist_idx.is_none() {
            return;
        }

        if target.album.is_some() || target.title.is_some() {
            self.library.active = LibActiveSelector::TrackSelector;
        } else {
            self.library.active = LibActiveSelector::ArtistSelector;
        }

        if target.album.is_none() {
            return;
        }
        if self.library.selected_item().is_some_and(|i| !i.fetched) {
            self.library.pending_jump = Some(target);
            return;
        }
        if let Some(artist) = self.library.selected_item_mut() {
            let mut idx: Option<usize> = None;
            artist.expand_all();
            if !target.file.is_empty() {
                idx = artist.contents().iter().position(|i| match i.item {
                    ItemRef::Song(s) => s.file == target.file,
                    _ => false,
                });
            }
            if idx.is_none() {
                if let Some(track_name) = target.title.as_ref() {
                    idx = artist.contents().iter().position(|i| match i.item {
                        ItemRef::Song(s) => {
                            s.title.as_ref() == Some(track_name)
                        }
                        _ => false,
                    });
                }
            }
            if idx.is_none() {
                if let Some(album_name) = target.album.as_ref() {
                    idx = artist.contents().iter().position(|i| match i.item {
                        ItemRef::Album(a) => a.name == *album_name,
                        _ => false,
                    });
                }
            }
            artist.set_selected(idx);
        }
    }

    pub fn retry_pending_jump(&mut self) {
        if let Some(target) = self.library.pending_jump.take() {
            self.jump_to(target);
        }
    }
}
