// youtube music's writes for an account: rating songs and editing the playlists this account owns

use crate::youtube::client::YouTubeClient;
use crate::youtube::innertube::InnerTube;
use crate::youtube::json::Json;
use serde_json::{json, Value};
use std::collections::HashSet;

impl InnerTube {
    // the local library is only touched after youtube accepts the rating, so a failed call changes nothing
    pub async fn rate_song(&self, video_id: &str, liked: bool) -> Result<(), String> {
        self.require_account().await?;
        self.post(
            rate_endpoint(liked),
            &YouTubeClient::WEB_REMIX,
            rate_body(video_id),
            &[],
        )
        .await?;
        Ok(())
    }

    // adds songs in chunks youtube accepts, stopping at the first refusal so half a batch is never retried blindly
    pub async fn add_to_playlist(&self, playlist_id: &str, video_ids: &[String]) -> Result<(), String> {
        self.require_account().await?;
        for chunk in video_ids.chunks(50) {
            let response = self
                .post(
                    "browse/edit_playlist",
                    &YouTubeClient::WEB_REMIX,
                    edit_body(playlist_id, add_actions(chunk)),
                    &[],
                )
                .await?;
            validate_write(&response)?;
        }
        Ok(())
    }

    // removing needs youtube's own setVideoId for the row, which only the playlist page knows
    pub async fn remove_from_playlist(&self, playlist_id: &str, video_id: &str) -> Result<(), String> {
        self.require_account().await?;
        let set_video_id = self.find_set_video_id(playlist_id, video_id).await?;
        let actions = Value::Array(vec![remove_action(&set_video_id, video_id)]);
        let response = self
            .post(
                "browse/edit_playlist",
                &YouTubeClient::WEB_REMIX,
                edit_body(playlist_id, actions),
                &[],
            )
            .await?;
        validate_write(&response)
    }

    async fn require_account(&self) -> Result<(), String> {
        if self.account().await.is_none() {
            return Err("Connect a YouTube Music account first.".to_string());
        }
        Ok(())
    }

    // a song's row in a playlist page, walked until the right video's setVideoId turns up
    pub async fn find_set_video_id(&self, playlist_id: &str, video_id: &str) -> Result<String, String> {
        let browse_id = if playlist_id.starts_with("VL") {
            playlist_id.to_string()
        } else {
            format!("VL{}", playlist_id)
        };
        let response = self
            .post(
                "browse",
                &YouTubeClient::WEB_REMIX,
                json!({ "browseId": browse_id }),
                &[],
            )
            .await?;
        let shelf = response
            .get("contents")
            .get("twoColumnBrowseResultsRenderer")
            .get("secondaryContents")
            .get("sectionListRenderer")
            .get("contents")
            .at(0)
            .get("musicPlaylistShelfRenderer");
        if let Some(found) = set_video_id_in_items(shelf.get("contents").array(), video_id) {
            return Ok(found);
        }

        let mut token = shelf
            .get("contents")
            .continuation()
            .or_else(|| shelf.continuation());
        let mut seen = HashSet::new();
        let mut pages = 0usize;
        while let Some(next) = next_token(&mut seen, token) {
            if pages >= 60 {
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
            if let Some(found) = set_video_id_in_items(continuation_items(&response), video_id) {
                return Ok(found);
            }
            token = continuation_token(&response);
        }
        Err("That song isn't in the playlist anymore.".to_string())
    }
}

pub fn rate_endpoint(liked: bool) -> &'static str {
    if liked {
        "like/like"
    } else {
        "like/removelike"
    }
}

pub fn rate_body(video_id: &str) -> Value {
    json!({ "target": { "videoId": video_id } })
}

pub fn add_actions(video_ids: &[String]) -> Value {
    Value::Array(
        video_ids
            .iter()
            .map(|id| json!({ "action": "ACTION_ADD_VIDEO", "addedVideoId": id }))
            .collect(),
    )
}

pub fn remove_action(set_video_id: &str, video_id: &str) -> Value {
    json!({
        "action": "ACTION_REMOVE_VIDEO",
        "setVideoId": set_video_id,
        "removedVideoId": video_id
    })
}

pub fn edit_body(playlist_id: &str, actions: Value) -> Value {
    json!({ "playlistId": playlist_id, "actions": actions })
}

// youtube answers some edits with no status at all, and only a status it did send can be a refusal
pub fn validate_write(response: &Json) -> Result<(), String> {
    match response.get("status").string() {
        Some(status) if status != "STATUS_SUCCEEDED" => {
            Err(format!("YouTube Music didn't accept that change ({status})."))
        }
        _ => Ok(()),
    }
}

// the action's own removedVideoId is the strongest signal, the tile's watch id is the fallback for older answers
pub fn set_video_id_in(renderer: &Json, video_id: &str) -> Option<String> {
    let actions = edit_actions(renderer);
    for action in &actions {
        if action.get("removedVideoId").string().as_deref() == Some(video_id) {
            if let Some(set_video_id) = action.get("setVideoId").string() {
                return Some(set_video_id);
            }
        }
    }
    if renderer_video_id(renderer).as_deref() == Some(video_id) {
        for action in &actions {
            if let Some(set_video_id) = action.get("setVideoId").string() {
                return Some(set_video_id);
            }
        }
    }
    None
}

fn set_video_id_in_items(items: &[Json], video_id: &str) -> Option<String> {
    items
        .iter()
        .find_map(|item| set_video_id_in(item.get("musicResponsiveListItemRenderer"), video_id))
}

fn edit_actions(renderer: &Json) -> Vec<&Json> {
    let mut actions = Vec::new();
    for item in renderer.get("menu").get("menuRenderer").get("items").array() {
        let service = item.get("menuServiceItemRenderer");
        let endpoint = service.get("serviceEndpoint").get("playlistEditEndpoint");
        // the real answers nest it under serviceEndpoint, older ones put it straight on the service item
        let endpoint = if endpoint.get("actions").exists() {
            endpoint
        } else {
            service.get("playlistEditEndpoint")
        };
        for action in endpoint.get("actions").array() {
            actions.push(action);
        }
    }
    actions
}

fn renderer_video_id(renderer: &Json) -> Option<String> {
    renderer
        .get("overlay")
        .get("musicItemThumbnailOverlayRenderer")
        .get("content")
        .get("musicPlayButtonRenderer")
        .get("playNavigationEndpoint")
        .get("watchEndpoint")
        .get("videoId")
        .string()
        .or_else(|| {
            renderer
                .get("playButton")
                .get("playNavigationEndpoint")
                .get("watchEndpoint")
                .get("videoId")
                .string()
        })
}

fn continuation_items(response: &Json) -> &[Json] {
    let appended = response
        .get("onResponseReceivedActions")
        .at(0)
        .get("appendContinuationItemsAction")
        .get("continuationItems");
    if appended.exists() {
        return appended.array();
    }
    response
        .get("continuationContents")
        .get("musicPlaylistShelfContinuation")
        .get("contents")
        .array()
}

fn continuation_token(response: &Json) -> Option<String> {
    let appended = response
        .get("onResponseReceivedActions")
        .at(0)
        .get("appendContinuationItemsAction")
        .get("continuationItems");
    if appended.exists() {
        return appended.continuation();
    }
    let shelf = response
        .get("continuationContents")
        .get("musicPlaylistShelfContinuation");
    shelf
        .get("contents")
        .continuation()
        .or_else(|| shelf.continuation())
}

fn next_token(seen: &mut HashSet<String>, token: Option<String>) -> Option<String> {
    let token = token?;
    seen.insert(token.clone()).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_name_like_and_unlike() {
        assert_eq!(rate_endpoint(true), "like/like");
        assert_eq!(rate_endpoint(false), "like/removelike");
    }

    #[test]
    fn body_names_the_video_under_target() {
        assert_eq!(
            rate_body("dQw4w9WgXcQ"),
            json!({ "target": { "videoId": "dQw4w9WgXcQ" } })
        );
    }

    #[test]
    fn add_actions_name_every_video_in_order() {
        let ids = vec!["one".to_string(), "two".to_string()];
        assert_eq!(
            add_actions(&ids),
            json!([
                { "action": "ACTION_ADD_VIDEO", "addedVideoId": "one" },
                { "action": "ACTION_ADD_VIDEO", "addedVideoId": "two" }
            ])
        );
    }

    #[test]
    fn remove_action_carries_the_set_and_removed_ids() {
        assert_eq!(
            remove_action("SET1", "VID1"),
            json!({
                "action": "ACTION_REMOVE_VIDEO",
                "setVideoId": "SET1",
                "removedVideoId": "VID1"
            })
        );
    }

    #[test]
    fn edit_body_wraps_the_playlist_and_its_actions() {
        let actions = add_actions(&["one".to_string()]);
        assert_eq!(
            edit_body("PL1", actions),
            json!({
                "playlistId": "PL1",
                "actions": [{ "action": "ACTION_ADD_VIDEO", "addedVideoId": "one" }]
            })
        );
    }

    #[test]
    fn validation_accepts_missing_or_succeeded_status() {
        assert!(validate_write(&Json(json!({}))).is_ok());
        assert!(validate_write(&Json(json!({ "status": "STATUS_SUCCEEDED" }))).is_ok());
        let refused = validate_write(&Json(json!({ "status": "STATUS_FAILED" })));
        assert!(refused.is_err_and(|message| message.contains("didn't accept")));
    }

    fn renderer(actions: Value, watch_video_id: Option<&str>) -> Json {
        let overlay = match watch_video_id {
            Some(id) => json!({
                "musicItemThumbnailOverlayRenderer": {
                    "content": {"musicPlayButtonRenderer": {
                        "playNavigationEndpoint": {"watchEndpoint": {"videoId": id}}
                    }}
                }
            }),
            None => json!({}),
        };
        Json(json!({
            "menu": {"menuRenderer": {"items": [{"menuServiceItemRenderer": {
                "serviceEndpoint": {"playlistEditEndpoint": {"actions": actions}}
            }}]}},
            "overlay": overlay
        }))
    }

    #[test]
    fn set_video_id_matches_the_removed_video() {
        let item = renderer(
            json!([{"setVideoId": "SET1", "removedVideoId": "VID1"}]),
            Some("VID1"),
        );
        assert_eq!(set_video_id_in(&item, "VID1").as_deref(), Some("SET1"));
        assert_eq!(set_video_id_in(&item, "VID2"), None);
    }

    #[test]
    fn set_video_id_accepts_the_direct_endpoint_too() {
        let item = Json(json!({
            "menu": {"menuRenderer": {"items": [{"menuServiceItemRenderer": {
                "playlistEditEndpoint": {"actions": [
                    {"setVideoId": "SET3", "removedVideoId": "VID3"}
                ]}
            }}]}}
        }));
        assert_eq!(set_video_id_in(&item, "VID3").as_deref(), Some("SET3"));
    }

    #[test]
    fn set_video_id_falls_back_to_the_play_button() {
        let item = renderer(json!([{"setVideoId": "SET2"}]), Some("VID2"));
        assert_eq!(set_video_id_in(&item, "VID2").as_deref(), Some("SET2"));
        assert_eq!(set_video_id_in(&item, "VID9"), None);
    }
}
