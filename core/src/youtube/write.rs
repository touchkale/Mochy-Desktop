// youtube music's like and unlike, the first write this app sends for an account

use crate::youtube::client::YouTubeClient;
use crate::youtube::innertube::InnerTube;
use serde_json::{json, Value};

impl InnerTube {
    // the local library is only touched after youtube accepts the rating, so a failed call changes nothing
    pub async fn rate_song(&self, video_id: &str, liked: bool) -> Result<(), String> {
        if self.account().await.is_none() {
            return Err("Connect a YouTube Music account first.".to_string());
        }
        self.post(
            rate_endpoint(liked),
            &YouTubeClient::WEB_REMIX,
            rate_body(video_id),
            &[],
        )
        .await?;
        Ok(())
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
}
