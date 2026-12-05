// the signed in listener's own youtube music library, read only: the playlists they made or follow, and their liked songs

use crate::library::{LibrarySnapshot, LibrarySource, MonthRecap, PlaylistSummary};
use crate::youtube::client::YouTubeClient;
use crate::youtube::innertube::InnerTube;
use crate::youtube::json::Json;
use crate::youtube::models::{PlaylistItem, PlaylistPage, YTItem};
use crate::youtube::renderers;
use serde_json::json;
use std::collections::HashSet;

// one playlist off youtube music's library grid, with whether this account may edit it there
pub struct YtPlaylist {
    pub item: PlaylistItem,
    pub owned: bool,
}

impl InnerTube {
    // the listener's playlists, following youtube's grid continuations up to a few hundred
    pub async fn library_playlists(&self) -> Result<Vec<YtPlaylist>, String> {
        let response = self
            .post(
                "browse",
                &YouTubeClient::WEB_REMIX,
                json!({ "browseId": "FEmusic_liked_playlists" }),
                &[],
            )
            .await?;
        let grid = library_grid(&response);
        // a signed out answer is a 200 with a sign in message and no grid, not an empty library
        if !grid.exists()
            && (find_key(&response, "signInEndpoint").is_some()
                || find_key(&response, "messageRenderer").is_some())
        {
            return Err("YouTube Music didn't accept the saved cookie. Reconnect with a fresh one.".to_string());
        }
        // the first grid starts with youtube's create tile, which is not a playlist
        let mut playlists = parse_playlists(grid.get("items").array(), true);
        let mut token = grid.continuation();
        let mut seen = HashSet::new();
        let mut pages = 0usize;

        while let Some(next) = next_token(&mut seen, token) {
            if playlists.len() >= 300 || pages >= 20 {
                break;
            }
            pages += 1;
            let response = self
                .post(
                    "browse",
                    &YouTubeClient::WEB_REMIX,
                    json!({}),
                    &[("continuation", next.as_str()), ("ctoken", next.as_str())],
                )
                .await?;
            playlists.extend(continuation_playlists(&response));
            token = continuation_token(&response);
        }

        playlists.truncate(300);
        Ok(playlists)
    }

    // a whole playlist, following its continuation until the cap or the last song
    pub async fn playlist_all(&self, playlist_id: &str, cap: usize) -> Result<PlaylistPage, String> {
        let mut page = self.playlist(playlist_id).await?;
        let mut token = page.continuation.take();
        let mut seen = HashSet::new();
        let mut pages = 0usize;
        loop {
            let Some(next) = next_token(&mut seen, token) else { break };
            if page.songs.len() >= cap || pages >= 60 {
                break;
            }
            pages += 1;
            let (mut songs, next_token) = self.playlist_continuation(&next).await?;
            page.songs.append(&mut songs);
            token = next_token;
        }
        if page.songs.len() >= cap {
            page.songs.truncate(cap);
        }
        // the whole list was followed, so there is nothing left for the page to continue
        page.continuation = None;
        Ok(page)
    }

    // the library tab's snapshot when a youtube music account is connected
    pub async fn yt_library_snapshot(&self, account_name: Option<String>) -> Result<LibrarySnapshot, String> {
        let playlists = self.library_playlists().await?;
        // the playlist grid is still useful without the liked songs, so that read only empties the liked list
        let liked = self.playlist_all("LM", 1000).await.ok();
        let mut snapshot = empty_yt_snapshot(account_name, None);
        if let Some(liked) = liked {
            snapshot.liked_ids = liked.songs.iter().map(|song| song.id.clone()).collect();
            snapshot.liked_songs = liked.songs;
        }
        snapshot.playlists = playlists
            .into_iter()
            .map(|playlist| {
                let song_count = playlist_song_count(playlist.item.song_count_text.as_deref());
                let covers: Vec<String> = playlist.item.thumbnail.into_iter().collect();
                PlaylistSummary {
                    id: playlist.item.id,
                    name: playlist.item.title,
                    created_at: 0,
                    song_ids: Vec::new(),
                    is_pinned: false,
                    covers,
                    cover: None,
                    description: None,
                    device_name: None,
                    device_id: None,
                    owned: playlist.owned,
                    song_count,
                }
            })
            .collect();
        Ok(snapshot)
    }
}

// a failed library read keeps the account signed in but tells the page why it's empty
pub fn yt_library_error(account_name: Option<String>, error: String) -> LibrarySnapshot {
    empty_yt_snapshot(account_name, Some(error))
}

fn empty_yt_snapshot(account_name: Option<String>, sync_error: Option<String>) -> LibrarySnapshot {
    LibrarySnapshot {
        liked_ids: Vec::new(),
        liked_songs: Vec::new(),
        recent_songs: Vec::new(),
        playlists: Vec::new(),
        on_repeat: None,
        forgotten_favorites: Vec::new(),
        gacha_pool: Vec::new(),
        recap: MonthRecap {
            month_label: String::new(),
            plays: 0,
            minutes: 0,
            top_songs: Vec::new(),
            top_artists: Vec::new(),
        },
        device_playlists: Vec::new(),
        source: LibrarySource::YouTubeMusic,
        account_name,
        sync_error,
    }
}

// the library page's grid, in either layout youtube returns
fn library_grid(response: &Json) -> &Json {
    let tabs = response
        .get("contents")
        .get("singleColumnBrowseResultsRenderer")
        .get("tabs");
    let section = tabs
        .at(0)
        .get("tabRenderer")
        .get("content")
        .get("sectionListRenderer");
    if section.exists() {
        // the library sometimes wraps its grid in an item section
        if let Some(items) = find_key(section, "itemSectionRenderer") {
            return items.get("contents").at(0).get("gridRenderer");
        }
        return section.get("contents").at(0).get("gridRenderer");
    }
    // without the section list the grid sits on tab 1, or tab 2 when the page has three tabs
    let index = if tabs.array().len() < 3 { 1 } else { 2 };
    tabs.at(index)
        .get("tabRenderer")
        .get("content")
        .get("sectionListRenderer")
        .get("contents")
        .at(0)
        .get("gridRenderer")
}

// ytmusicapi's find_object_by_key: the first renderer carrying this key anywhere under the section
fn find_key<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    let direct = value.get(key);
    if direct.exists() {
        return Some(direct);
    }
    for child in value.values().into_iter().chain(value.array()) {
        if let Some(found) = find_key(child, key) {
            return Some(found);
        }
    }
    None
}

fn parse_playlists(items: &[Json], skip_first: bool) -> Vec<YtPlaylist> {
    let mut playlists = Vec::new();
    for item in items.iter().skip(usize::from(skip_first)) {
        let renderer = item.get("musicTwoRowItemRenderer");
        if !renderer.exists() {
            continue;
        }
        let Some(YTItem::Playlist(playlist)) = renderers::two_row_item(renderer) else {
            continue;
        };
        let owned = playlist_owned(renderer, &playlist.id);
        playlists.push(YtPlaylist { item: playlist, owned });
    }
    playlists
}

// youtube's own rule: only a playlist this account made offers its editor for the same id
fn playlist_owned(renderer: &Json, playlist_id: &str) -> bool {
    renderer
        .get("menu")
        .get("menuRenderer")
        .get("items")
        .array()
        .iter()
        .any(|item| {
            item.get("menuNavigationItemRenderer")
                .get("navigationEndpoint")
                .get("playlistEditorEndpoint")
                .get("playlistId")
                .string()
                .is_some_and(|editor_id| editor_id == playlist_id)
        })
}

// the tile says "1,234 songs", so commas go before the first number is read
fn playlist_song_count(text: Option<&str>) -> Option<usize> {
    let text = text?.replace(',', "");
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

// continuations are followed once each and only for a bounded number of pages, so a broken server can't loop
fn next_token(seen: &mut HashSet<String>, token: Option<String>) -> Option<String> {
    let token = token?;
    seen.insert(token.clone()).then_some(token)
}

// continuation pages arrive as either a grid or an append action on the first page
fn continuation_grid(response: &Json) -> &Json {
    response.get("continuationContents").get("gridContinuation")
}

fn continuation_playlists(response: &Json) -> Vec<YtPlaylist> {
    let grid = continuation_grid(response);
    if grid.exists() {
        return parse_playlists(grid.get("items").array(), false);
    }
    let appended = response
        .get("onResponseReceivedActions")
        .at(0)
        .get("appendContinuationItemsAction")
        .get("continuationItems");
    parse_playlists(appended.array(), false)
}

fn continuation_token(response: &Json) -> Option<String> {
    let grid = continuation_grid(response);
    if grid.exists() {
        return grid.continuation();
    }
    response
        .get("onResponseReceivedActions")
        .at(0)
        .get("appendContinuationItemsAction")
        .get("continuationItems")
        .continuation()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn response(value: Value) -> Json {
        Json(value)
    }

    fn renderer(title: &str, id: &str, count: &str, editor: bool) -> Value {
        let menu = if editor {
            json!({"menuRenderer": {"items": [{"menuNavigationItemRenderer": {"navigationEndpoint": {"playlistEditorEndpoint": {"playlistId": id}}}}]}})
        } else {
            json!({"menuRenderer": {"items": [{"menuServiceItemRenderer": {"text": {"runs": [{"text": "Share"}]}}}]}})
        };
        json!({
            "musicTwoRowItemRenderer": {
                "title": {"runs": [{"text": title}]},
                "navigationEndpoint": {"browseEndpoint": {
                    "browseId": format!("VL{id}"),
                    "browseEndpointContextSupportedConfigs": {
                        "browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_PLAYLIST"}
                    }
                }},
                "thumbnailRenderer": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                    {"url": format!("https://example.com/{id}.jpg"), "width": 120, "height": 120}
                ]}}},
                "subtitle": {"runs": [{"text": "Raj"}, {"text": " · "}, {"text": count}]},
                "menu": menu
            }
        })
    }

    fn grid(items: Vec<Value>, token: Option<&str>) -> Value {
        let continuations = match token {
            Some(token) => json!([{"nextContinuationData": {"continuation": token}}]),
            None => json!([]),
        };
        json!({"gridRenderer": {"items": items, "continuations": continuations}})
    }

    #[test]
    fn library_grid_reads_the_direct_grid_on_tab_zero() {
        let grid = grid(vec![renderer("Road Trip", "PL1", "12 songs", true)], Some("TOKEN"));
        let content = json!({"sectionListRenderer": {"contents": [grid]}});
        let tabs = json!([{"tabRenderer": {"content": content}}]);
        let body = json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": tabs}}});
        let response = response(body);
        let found = library_grid(&response);
        let playlists = parse_playlists(found.get("items").array(), false);
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].item.title, "Road Trip");
        assert_eq!(playlists[0].item.id, "PL1");
        assert_eq!(found.continuation().as_deref(), Some("TOKEN"));
    }

    #[test]
    fn library_grid_finds_a_wrapped_item_section_renderer() {
        let grid = grid(vec![renderer("Wrapped", "PL7", "2 songs", false)], None);
        let section = json!({"contents": [{"itemSectionRenderer": {"contents": [grid]}}]});
        let content = json!({"sectionListRenderer": section});
        let tabs = json!([{"tabRenderer": {"content": content}}]);
        let body = json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": tabs}}});
        let playlists = parse_playlists(library_grid(&response(body)).get("items").array(), false);
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].item.title, "Wrapped");
    }

    #[test]
    fn library_grid_falls_back_to_tab_two_when_there_are_three_tabs() {
        let wrong = json!({"sectionListRenderer": {"contents": [grid(vec![renderer("Wrong", "PLw", "1 song", false)], None)]}});
        let right = json!({"sectionListRenderer": {"contents": [grid(vec![renderer("Right", "PLr", "3 songs", false)], None)]}});
        let tabs = json!([
            {"tabRenderer": {"content": {}}},
            {"tabRenderer": {"content": wrong}},
            {"tabRenderer": {"content": right}}
        ]);
        let body = json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": tabs}}});
        let playlists = parse_playlists(library_grid(&response(body)).get("items").array(), false);
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].item.title, "Right");
    }

    #[test]
    fn library_grid_falls_back_to_tab_one_when_there_are_two_tabs() {
        let grid = grid(vec![renderer("Two tabs", "PL2", "3 songs", false)], None);
        let content = json!({"sectionListRenderer": {"contents": [grid]}});
        let tabs = json!([
            {"tabRenderer": {"content": {}}},
            {"tabRenderer": {"content": content}}
        ]);
        let body = json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": tabs}}});
        let playlists = parse_playlists(library_grid(&response(body)).get("items").array(), false);
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].item.title, "Two tabs");
    }

    #[test]
    fn the_first_grid_item_is_the_create_tile_and_a_real_playlist_named_new_playlist_survives() {
        let items = response(json!([
            renderer("New playlist", "PLcreate", "0 songs", false),
            renderer("New playlist", "PLreal", "7 songs", false),
            renderer("Road Trip", "PL1", "12 songs", true),
        ]));
        let playlists = parse_playlists(items.array(), true);
        let ids: Vec<&str> = playlists.iter().map(|p| p.item.id.as_str()).collect();
        assert_eq!(ids, vec!["PLreal", "PL1"]);
    }

    fn renderer_with_editor(title: &str, id: &str, editor_id: &str) -> Value {
        let mut value = renderer(title, id, "1 song", true);
        value["musicTwoRowItemRenderer"]["menu"]["menuRenderer"]["items"][0]["menuNavigationItemRenderer"]
            ["navigationEndpoint"]["playlistEditorEndpoint"]["playlistId"] = json!(editor_id);
        value
    }

    #[test]
    fn ownership_requires_the_editor_to_name_the_same_playlist() {
        let mine = Json(renderer("Mine", "PL3", "2 songs", true));
        let theirs = Json(renderer("Theirs", "PL4", "4 songs", false));
        let mismatched = Json(renderer_with_editor("Other", "PL5", "PLother"));
        assert!(playlist_owned(mine.get("musicTwoRowItemRenderer"), "PL3"));
        assert!(!playlist_owned(theirs.get("musicTwoRowItemRenderer"), "PL4"));
        assert!(!playlist_owned(mismatched.get("musicTwoRowItemRenderer"), "PL5"));
    }

    #[test]
    fn song_counts_ignore_commas_and_words() {
        assert_eq!(playlist_song_count(Some("1,234 songs")), Some(1234));
        assert_eq!(playlist_song_count(Some("12 songs")), Some(12));
        assert_eq!(playlist_song_count(Some("Playlist")), None);
        assert_eq!(playlist_song_count(None), None);
    }

    #[test]
    fn repeated_continuation_tokens_are_only_followed_once() {
        let mut seen = HashSet::new();
        assert_eq!(next_token(&mut seen, Some("A".into())), Some("A".to_string()));
        assert_eq!(next_token(&mut seen, Some("A".into())), None);
        assert_eq!(next_token(&mut seen, Some("B".into())), Some("B".to_string()));
        assert_eq!(next_token(&mut seen, None), None);
    }

    #[test]
    fn continuation_does_not_skip_its_first_playlist() {
        let body = json!({
            "continuationContents": {"gridContinuation": {
                "items": [
                    renderer("First", "PL8", "5 songs", false),
                    renderer("Second", "PL9", "6 songs", false)
                ],
                "continuations": [{"nextContinuationData": {"continuation": "TOKEN2"}}]
            }}
        });
        let response = response(body);
        let playlists = continuation_playlists(&response);
        assert_eq!(playlists.len(), 2);
        assert_eq!(playlists[0].item.title, "First");
        assert_eq!(continuation_token(&response).as_deref(), Some("TOKEN2"));
    }

    #[test]
    fn continuation_reads_the_append_action_shape() {
        let body = json!({
            "onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": [
                renderer("Later", "PL6", "6 songs", false),
                renderer("Last", "PL10", "4 songs", false),
                {"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "TOKEN3"}}}}
            ]}}]
        });
        let response = response(body);
        let playlists = continuation_playlists(&response);
        assert_eq!(playlists.len(), 2);
        assert_eq!(playlists[0].item.title, "Later");
        assert_eq!(continuation_token(&response).as_deref(), Some("TOKEN3"));
    }
}
