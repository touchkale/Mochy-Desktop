// the integrations page in settings, discord's status with a live preview of what friends see, plus last.fm and listenbrainz scrobbling

use super::integrations::{accounts, activity, scrobbling_on};
use super::settings::{action_pill, back_button, card_group, light_badge, page_title, row_divider, section_title, slider_row, toggle_row};
use super::settings_prefs::{pref_bool, pref_f32, pref_str, set_pref};
use super::Shell;
use crate::backend::Backend;
use crate::gfx::{Color, Rect};
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, paint, row, text, El, Painter, Ui};
use crate::widgets::{hover, text_field, TextFieldOpts};
use mochy_core::integrations::discord::DiscordStatus;
use mochy_core::youtube::models::{AlbumRef, ArtistRef, SongItem};
use serde_json::json;

const GREEN: Color = Color::hex(0x4ade80);
const HUB_BG: Color = Color::hex(0x1f1f1f);
// discord's own dark popout colours, so the preview reads like the real thing
const DC_CARD: Color = Color::hex(0x111214);
const DC_TEXT: Color = Color::hex(0xdbdee1);
const DC_MUTED: Color = Color::hex(0xb5bac1);
const DC_BUTTON: Color = Color::hex(0x4e5058);

// the text being typed on these pages, copied from settings when a page opens and written back as it changes
#[derive(Default)]
pub(crate) struct IntegrationsUi {
    pub sub: Option<&'static str>,
    loaded: bool,
    details: String,
    state: String,
    large_text: String,
    client_id: String,
    lb_token: String,
    lfm_key: String,
    lfm_secret: String,
    pub lastfm_waiting: bool,
    pub lb_checking: bool,
    yt_cookie: String,
    yt_name: Option<String>,
    yt_handle: Option<String>,
    yt_checking: bool,
    yt_error: Option<String>,
    yt_expired: bool,
    yt_linked: usize,
    yt_syncing: bool,
    yt_sync_note: Option<String>,
    yt_brave_checking: bool,
}

impl IntegrationsUi {
    pub fn reset(&mut self) {
        self.sub = None;
        self.loaded = false;
        // a pasted session shouldn't sit in memory once the settings pages are left
        self.yt_cookie.clear();
        self.yt_error = None;
        self.yt_checking = false;
        self.yt_expired = false;
        self.yt_syncing = false;
        self.yt_brave_checking = false;
    }
}

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if !shell.settings_ui.integrations.loaded {
        load_fields(shell);
    }
    if ui.clicked(id("int-back")) {
        shell.settings_ui.integrations.sub = None;
    }
    for (me, sub) in [("int-open-discord", "discord"), ("int-open-lastfm", "lastfm"), ("int-open-lb", "listenbrainz"), ("int-open-yt", "ytmusic")] {
        if ui.clicked(id(me)) {
            shell.settings_ui.integrations.sub = Some(sub);
        }
    }
    match shell.settings_ui.integrations.sub {
        Some("discord") => discord_page(shell, ui, dirty),
        Some("lastfm") => lastfm_page(shell, ui, dirty),
        Some("listenbrainz") => listenbrainz_page(shell, ui, dirty),
        Some("ytmusic") => ytmusic_page(shell, ui),
        _ => hub(shell, ui, dirty),
    }
}

fn load_fields(shell: &mut Shell) {
    let s = &shell.settings;
    let f = &mut shell.settings_ui.integrations;
    f.details = pref_str(s, &["integrations", "discord", "details"], "{name}").to_string();
    f.state = pref_str(s, &["integrations", "discord", "state"], "{artist}").to_string();
    f.large_text = pref_str(s, &["integrations", "discord", "largeText"], "{album}").to_string();
    f.client_id = pref_str(s, &["integrations", "discord", "clientId"], "").to_string();
    f.lb_token = pref_str(s, &["integrations", "listenbrainz", "token"], "").to_string();
    f.lfm_key = pref_str(s, &["integrations", "lastfm", "key"], "").to_string();
    f.lfm_secret = pref_str(s, &["integrations", "lastfm", "secret"], "").to_string();
    f.loaded = true;
    // validate the saved session on open so an expired cookie shows its real state, not a stale cached name
    shell.settings_ui.integrations.yt_checking = true;
    shell.settings_ui.integrations.yt_error = None;
    shell.backend.ytmusic_check();
    shell.backend.yt_sync_status();
}

fn hub<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let s = &shell.settings;
    let discord_on = pref_bool(s, &["integrations", "discord", "enabled"], true);
    let (discord_line, discord_live) = match (discord_on, shell.backend.discord_status()) {
        (false, _) => ("Off".to_string(), false),
        (true, DiscordStatus::Connected) => ("Showing on your profile".to_string(), true),
        (true, _) if discord_client_missing(shell) => ("Needs an application ID".to_string(), false),
        (true, _) => ("Waiting for the Discord app".to_string(), false),
    };
    let lfm_user = pref_str(s, &["integrations", "lastfm", "user"], "").to_string();
    let lb_user = pref_str(s, &["integrations", "listenbrainz", "user"], "").to_string();
    let yt_name = shell.settings_ui.integrations.yt_name.clone();
    let yt_expired = shell.settings_ui.integrations.yt_expired;
    let yt_line = match (&yt_name, yt_expired) {
        (Some(name), true) => format!("Cookie expired for {name}"),
        (Some(name), false) => format!("Signed in as {name}"),
        (None, _) => "Not connected".to_string(),
    };
    let signed = |user: &str| if user.is_empty() { "Not connected".to_string() } else { format!("Signed in as {user}") };

    let scrobble = scrobbling_on(s);
    let at = pref_f32(s, &["integrations", "scrobbleAt"], 0.5).clamp(0.3, 1.0);
    let (r_scrob, f_scrob) = toggle_row(ui, id("int-scrobble"), Some("chart"), "Scrobble", scrobble);
    let (r_at, at_changed) = slider_row(ui, id("int-scrobble-at"), "Scrobble after", format!("{}%", (at * 100.0).round() as i32), at, 0.3, 1.0, 0.05);
    if f_scrob {
        set_pref(&mut shell.settings, &["integrations", "scrobble"], json!(!scrobble));
        *dirty = true;
    }
    if let Some(v) = at_changed {
        set_pref(&mut shell.settings, &["integrations", "scrobbleAt"], json!(v));
        *dirty = true;
    }
    let mut note = None;
    if let Some(err) = shell.integrations.last_error.clone() {
        note = Some(text(format!("{err} didn't take the last scrobble. It'll keep trying with the next song."), font(12.5, TEXT_SECONDARY)).margin(10.0, 0.0, 0.0, 8.0));
    }

    col()
        .w_full()
        .gap(12.0)
        .child(page_title("Integrations"))
        .child(hub_card(ui, "int-open-discord", "share", "Discord", discord_line, discord_live))
        .child(hub_card(ui, "int-open-lastfm", "chart", "Last.fm", signed(&lfm_user), !lfm_user.is_empty()))
        .child(hub_card(ui, "int-open-lb", "music", "ListenBrainz", signed(&lb_user), !lb_user.is_empty()))
        .child(hub_card(ui, "int-open-yt", "music", "YouTube Music", yt_line, yt_name.is_some() && !yt_expired))
        .child(section_title("Scrobbling"))
        .child(card_group().child(r_scrob).child(row_divider()).child(r_at))
        .child_opt(note)
}

fn hub_card<'a>(ui: &mut Ui, me: &'static str, glyph: &'static str, title: &'static str, line: String, live: bool) -> El<'a> {
    let me = id(me);
    let h = hover(ui, me);
    row()
        .id(me)
        .w_full()
        .pad(16.0, 18.0, 16.0, 18.0)
        .gap(14.0)
        .radius(26.0)
        .bg(HUB_BG.lerp(Color::hex(0x2a2a2a), h))
        .child(light_badge(glyph))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(row().gap(7.0).align_center().child(text(title, bold(15.5, TEXT))).child_if(live, || div().size(7.0, 7.0).radius(3.5).bg(GREEN)))
                .child(text(line, font(12.5, TEXT_SECONDARY).lines(1))),
        )
        .child(icon("chevron", 15.0, TEXT_SECONDARY))
}

fn discord_client_missing(shell: &Shell) -> bool {
    option_env!("DISCORD_CLIENT_ID").is_none() && pref_str(&shell.settings, &["integrations", "discord", "clientId"], "").trim().is_empty()
}

fn discord_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let s = &shell.settings;
    let on = pref_bool(s, &["integrations", "discord", "enabled"], true);
    let hide = pref_bool(s, &["integrations", "discord", "clearOnPause"], false);
    let buttons = pref_bool(s, &["integrations", "discord", "buttons"], true);
    let listening = pref_str(s, &["integrations", "discord", "kind"], "listening") != "playing";
    let (r_on, f_on) = toggle_row(ui, id("dc-on"), Some("share"), "Show on my profile", on);
    let (r_hide, f_hide) = toggle_row(ui, id("dc-hide"), Some("pause"), "Hide while paused", hide);
    let (r_btn, f_btn) = toggle_row(ui, id("dc-buttons"), Some("link"), "Buttons", buttons);
    for (flip, key, was) in [(f_on, "enabled", on), (f_hide, "clearOnPause", hide), (f_btn, "buttons", buttons)] {
        if flip {
            set_pref(&mut shell.settings, &["integrations", "discord", key], json!(!was));
            *dirty = true;
        }
    }
    for (i, kind) in ["listening", "playing"].iter().enumerate() {
        if ui.clicked(id_at("dc-kind", i)) {
            set_pref(&mut shell.settings, &["integrations", "discord", "kind"], json!(kind));
            *dirty = true;
        }
    }
    let kinds = ["Listening", "Playing"].iter().enumerate().fold(row().gap(7.0), |r, (i, label)| r.child(chip(ui, id_at("dc-kind", i), label, (i == 0) == listening)));

    let fields = [
        ("dc-details", "Top line", "details", 0usize),
        ("dc-state", "Second line", "state", 1),
        ("dc-large", "Cover hover text", "largeText", 2),
    ];
    let mut lines = card_group().pad(14.0, 14.0, 14.0, 14.0).gap(12.0);
    for (me, label, key, slot) in fields {
        let value = match slot {
            0 => &mut shell.settings_ui.integrations.details,
            1 => &mut shell.settings_ui.integrations.state,
            _ => &mut shell.settings_ui.integrations.large_text,
        };
        let (field, changed, _) = text_field(ui, id(me), value, TextFieldOpts { placeholder: "Leave empty to hide this line", max_len: 120, ..TextFieldOpts::default() });
        if changed {
            let v = value.clone();
            set_pref(&mut shell.settings, &["integrations", "discord", key], json!(v));
            *dirty = true;
        }
        lines = lines.child(col().gap(6.0).child(text(label, bold(12.5, TEXT_SECONDARY)).margin(0.0, 0.0, 0.0, 4.0)).child(field));
    }
    let tokens = ["{name}", "{artist}", "{album}", "{app}"].iter().fold(row().gap(6.0).wrap(), |r, t| {
        r.child(row().px(9.0).py(4.0).radius(999.0).bg(Color::WHITE.with_alpha(0.08)).child(text(*t, font(11.5, TEXT_SECONDARY))))
    });
    lines = lines.child(tokens);

    let (id_field, id_changed, _) = text_field(
        ui,
        id("dc-client"),
        &mut shell.settings_ui.integrations.client_id,
        TextFieldOpts { placeholder: if option_env!("DISCORD_CLIENT_ID").is_some() { "Built in" } else { "Application ID" }, max_len: 24, digits_only: true, ..TextFieldOpts::default() },
    );
    if id_changed {
        let v = shell.settings_ui.integrations.client_id.clone();
        set_pref(&mut shell.settings, &["integrations", "discord", "clientId"], json!(v));
        *dirty = true;
    }

    let preview = discord_preview(shell, ui);
    col()
        .w_full()
        .child(back_button(ui, id("int-back"), "Integrations"))
        .child(page_title("Discord"))
        .child(preview)
        .child(card_group().margin(14.0, 0.0, 0.0, 0.0).child(r_on).child(row_divider()).child(r_hide).child(row_divider()).child(r_btn))
        .child(section_title("Activity"))
        .child(kinds.margin(0.0, 0.0, 0.0, 4.0))
        .child(section_title("Lines"))
        .child(lines)
        .child(section_title("Discord app"))
        .child(card_group().pad(14.0, 14.0, 14.0, 14.0).child(id_field))
}

fn chip<'a>(ui: &mut Ui, me: crate::ui::Id, label: &'static str, active: bool) -> El<'a> {
    let h = hover(ui, me);
    row()
        .id(me)
        .px(14.0)
        .py(8.0)
        .radius(999.0)
        .bg(if active { Color::WHITE } else { Color::WHITE.with_alpha(0.09 + 0.07 * h) })
        .child(text(label, bold(13.0, if active { Color::BLACK } else { TEXT })))
}

// what friends see in discord, the playing song or a stand-in, built from the same activity discord is sent
fn discord_preview<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let sample = SongItem {
        id: "dQw4w9WgXcQ".into(),
        title: "Song name".into(),
        artists: vec![ArtistRef { name: "Artist".into(), id: None }],
        album: Some(AlbumRef { id: String::new(), name: "Album".into() }),
        duration: Some(214),
        thumbnail: String::new(),
        explicit: false,
        music_video_type: None,
        source: None,
    };
    let playing = shell.playing();
    let song = shell.current.clone().unwrap_or(sample);
    let (position, duration) = if shell.current.is_some() { (shell.player.position(), shell.player.duration()) } else { (72.0, 214.0) };
    let a = activity(&shell.settings, &song, position, duration, playing || shell.current.is_none());
    let scale = 2.0;
    let cover = a.large_image.as_deref().and_then(|url| shell.images.get(&shell.backend, url, 80.0, 80.0, scale));
    let heading = if a.kind == 2 { "LISTENING TO MOCHY" } else { "PLAYING MOCHY" };
    let art = match cover {
        Some(img) => image(img).size(80.0, 80.0).radius(10.0).clip(),
        None => row().size(80.0, 80.0).radius(10.0).center().bg(Color::hex(0x2b2d31)).child(icon("music", 26.0, DC_MUTED)),
    };
    let mut words = col().grow(1.0).min_w(0.0).gap(3.0).justify_center();
    if let Some(d) = a.details.clone() {
        words = words.child(text(d, bold(14.0, DC_TEXT).lines(1)));
    }
    if let Some(s) = a.state.clone() {
        words = words.child(text(s, font(13.0, DC_MUTED).lines(1)));
    }
    if let Some(t) = a.large_text.clone() {
        words = words.child(text(t, font(12.0, DC_MUTED).lines(1)));
    }
    let progress = if a.end_ms.is_some() && duration > 0.0 { (position / duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let bar = if a.end_ms.is_some() {
        Some(
            col()
                .w_full()
                .gap(4.0)
                .margin(10.0, 0.0, 0.0, 0.0)
                .child(paint(move |p: &mut Painter<'_>, r: Rect| {
                    p.scene.fill(Rect::new(r.x, r.y, r.w, 4.0), 2.0, DC_BUTTON);
                    p.scene.fill(Rect::new(r.x, r.y, r.w * progress, 4.0), 2.0, Color::WHITE);
                }).w_full().h(4.0))
                .child(row().justify_between().child(text(clock(position), font(11.0, DC_MUTED))).child(text(clock(duration), font(11.0, DC_MUTED)))),
        )
    } else if a.start_ms.is_some() {
        Some(text(format!("{} elapsed", clock(position)), font(12.0, DC_MUTED)).margin(8.0, 0.0, 0.0, 0.0))
    } else {
        None
    };
    let mut card = col()
        .w_full()
        .max_w(420.0)
        .p(16.0)
        .radius(18.0)
        .bg(DC_CARD)
        .stroke(1.0, Color::WHITE.with_alpha(0.06))
        .child(text(heading, bold(11.5, DC_TEXT).tracking(0.04)).margin(0.0, 0.0, 10.0, 0.0))
        .child(row().w_full().gap(12.0).child(art).child(words))
        .child_opt(bar);
    for (i, (label, _)) in a.buttons.iter().enumerate() {
        let me = id_at("dc-preview-btn", i);
        let h = hover(ui, me);
        card = card.child(
            row().id(me).w_full().h(32.0).radius(6.0).center().margin(8.0, 0.0, 0.0, 0.0).bg(DC_BUTTON.lerp(Color::hex(0x6d6f78), h)).child(text(label.clone(), bold(13.0, Color::WHITE))),
        );
    }
    let caption = if shell.current.is_some() { "Live preview" } else { "Preview, with a stand-in song" };
    col().w_full().gap(8.0).child(card).child(text(caption, font(12.0, TEXT_TERTIARY)).margin(0.0, 0.0, 0.0, 6.0))
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn lastfm_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let user = pref_str(&shell.settings, &["integrations", "lastfm", "user"], "").to_string();
    if ui.clicked(id("lfm-connect")) && !shell.settings_ui.integrations.lastfm_waiting {
        let acc = accounts(&shell.settings);
        shell.settings_ui.integrations.lastfm_waiting = true;
        shell.backend.lastfm_connect(acc.lastfm_key, acc.lastfm_secret);
    }
    if ui.clicked(id("lfm-disconnect")) {
        set_pref(&mut shell.settings, &["integrations", "lastfm", "session"], json!(""));
        set_pref(&mut shell.settings, &["integrations", "lastfm", "user"], json!(""));
        *dirty = true;
    }
    let account = if user.is_empty() {
        let label = if shell.settings_ui.integrations.lastfm_waiting { "Waiting for you in the browser..." } else { "Connect Last.fm" };
        row().p(12.0).child(action_pill(ui, id("lfm-connect"), label, false, true))
    } else {
        row()
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(12.0)
            .align_center()
            .child(light_badge("check"))
            .child(text(format!("Signed in as {user}"), bold(14.0, TEXT)).grow(1.0).min_w(0.0))
            .child(action_pill(ui, id("lfm-disconnect"), "Disconnect", true, false))
    };
    let mut keys = card_group().pad(14.0, 14.0, 14.0, 14.0).gap(10.0);
    let built_in = mochy_core::integrations::scrobble::LASTFM_KEY.is_some();
    for (me, slot, key, hint) in [("lfm-key", 0, "key", "API key"), ("lfm-secret", 1, "secret", "Shared secret")] {
        let value = if slot == 0 { &mut shell.settings_ui.integrations.lfm_key } else { &mut shell.settings_ui.integrations.lfm_secret };
        let placeholder = if built_in { "Built in" } else { hint };
        let (field, changed, _) = text_field(ui, id(me), value, TextFieldOpts { placeholder, max_len: 64, ..TextFieldOpts::default() });
        if changed {
            let v = value.clone();
            set_pref(&mut shell.settings, &["integrations", "lastfm", key], json!(v));
            *dirty = true;
        }
        keys = keys.child(field);
    }
    col()
        .w_full()
        .child(back_button(ui, id("int-back"), "Integrations"))
        .child(page_title("Last.fm"))
        .child(card_group().child(account))
        .child(section_title("Your own API key"))
        .child(keys)
}

fn listenbrainz_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let user = pref_str(&shell.settings, &["integrations", "listenbrainz", "user"], "").to_string();
    if ui.clicked(id("lb-connect")) && !shell.settings_ui.integrations.lb_checking {
        let token = shell.settings_ui.integrations.lb_token.trim().to_string();
        if token.is_empty() {
            shell.toast("Paste your ListenBrainz token first.".into());
        } else {
            shell.settings_ui.integrations.lb_checking = true;
            shell.backend.listenbrainz_check(token);
        }
    }
    if ui.clicked(id("lb-disconnect")) {
        set_pref(&mut shell.settings, &["integrations", "listenbrainz", "token"], json!(""));
        set_pref(&mut shell.settings, &["integrations", "listenbrainz", "user"], json!(""));
        shell.settings_ui.integrations.lb_token.clear();
        *dirty = true;
    }
    let body = if user.is_empty() {
        let (field, _, submitted) = text_field(ui, id("lb-token"), &mut shell.settings_ui.integrations.lb_token, TextFieldOpts { placeholder: "User token", max_len: 64, ..TextFieldOpts::default() });
        if submitted && !shell.settings_ui.integrations.lb_checking && !shell.settings_ui.integrations.lb_token.trim().is_empty() {
            shell.settings_ui.integrations.lb_checking = true;
            shell.backend.listenbrainz_check(shell.settings_ui.integrations.lb_token.trim().to_string());
        }
        let label = if shell.settings_ui.integrations.lb_checking { "Checking..." } else { "Connect" };
        card_group().pad(14.0, 14.0, 14.0, 14.0).gap(10.0).child(field).child(row().child(action_pill(ui, id("lb-connect"), label, false, true)))
    } else {
        card_group().child(
            row()
                .w_full()
                .px(14.0)
                .py(12.0)
                .gap(12.0)
                .align_center()
                .child(light_badge("check"))
                .child(text(format!("Signed in as {user}"), bold(14.0, TEXT)).grow(1.0).min_w(0.0))
                .child(action_pill(ui, id("lb-disconnect"), "Disconnect", true, false)),
        )
    };
    col().w_full().child(back_button(ui, id("int-back"), "Integrations")).child(page_title("ListenBrainz")).child(body)
}

// the youtube music account, connected by pasting the whole cookie header devtools shows
fn ytmusic_page<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let signed_in = shell.settings_ui.integrations.yt_name.is_some();
    let checking = shell.settings_ui.integrations.yt_checking;
    let expired = shell.settings_ui.integrations.yt_expired;
    let error = shell.settings_ui.integrations.yt_error.clone();
    let brave_checking = shell.settings_ui.integrations.yt_brave_checking;
    if cfg!(target_os = "macos") && ui.clicked(id("yt-brave")) && !brave_checking {
        shell.settings_ui.integrations.yt_brave_checking = true;
        shell.settings_ui.integrations.yt_error = None;
        shell.backend.yt_brave_refresh();
    }
    let brave_label = if brave_checking { "Reading Brave..." } else { "Refresh from Brave" };

    if signed_in {
        if ui.clicked(id("yt-check")) && !checking {
            shell.settings_ui.integrations.yt_checking = true;
            shell.settings_ui.integrations.yt_error = None;
            shell.backend.ytmusic_check();
        }
        // the backend lock is the real guarantee, this only keeps a second request off a busy one
        if ui.clicked(id("yt-disconnect")) && !checking {
            shell.backend.ytmusic_disconnect();
        }
    }

    let body = if signed_in {
        let name = shell.settings_ui.integrations.yt_name.clone().unwrap_or_default();
        let handle = shell.settings_ui.integrations.yt_handle.clone();
        let label = if checking { "Checking..." } else { "Check" };
        let title = if expired {
            format!("Cookie expired for {name}")
        } else {
            format!("Signed in as {name}")
        };
        let mut account_row = row()
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(12.0)
            .align_center()
            .child(light_badge("check"))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text(title, bold(14.0, TEXT)))
                    .child_if(handle.is_some(), || text(handle.unwrap_or_default(), font(12.5, TEXT_SECONDARY))),
            );
        if cfg!(target_os = "macos") {
            account_row = account_row.child(action_pill(ui, id("yt-brave"), brave_label, false, false));
        }
        account_row = account_row
            .child(action_pill(ui, id("yt-check"), label, false, false))
            .child(action_pill(ui, id("yt-disconnect"), "Disconnect", true, false));
        card_group().child(account_row)
    } else {
        let (field, _, submitted) = text_field(
            ui,
            id("yt-cookie"),
            &mut shell.settings_ui.integrations.yt_cookie,
            TextFieldOpts { placeholder: "Cookie: __Secure-3PAPISID=...", max_len: 8192, ..TextFieldOpts::default() },
        );
        if ui.clicked(id("yt-paste")) {
            if let Some(pasted) = crate::system::paste_text() {
                // a header copied from devtools wraps, and the field would keep every line
                let pasted: String = pasted.trim().chars().take(8192).collect();
                shell.settings_ui.integrations.yt_cookie = pasted;
                shell.settings_ui.integrations.yt_error = None;
            }
        }
        if (ui.clicked(id("yt-connect")) || submitted) && !shell.settings_ui.integrations.yt_checking {
            let cookie = shell.settings_ui.integrations.yt_cookie.trim().to_string();
            if cookie.is_empty() {
                shell.toast("Paste your YouTube Music cookie first.".into());
            } else {
                shell.settings_ui.integrations.yt_checking = true;
                shell.settings_ui.integrations.yt_error = None;
                shell.backend.ytmusic_connect(cookie);
            }
        }
        let label = if checking { "Checking..." } else { "Connect" };
        let mut card = card_group().pad(14.0, 14.0, 14.0, 14.0).gap(10.0);
        if cfg!(target_os = "macos") {
            card = card.child(
                col()
                    .w_full()
                    .gap(8.0)
                    .child(action_pill(ui, id("yt-brave"), brave_label, false, true))
                    .child(
                        text(
                            "Reads the current music.youtube.com session from Brave. macOS may ask for Keychain access; no cookie is shown.",
                            font(12.0, TEXT_SECONDARY).line_height(1.3).lines(2),
                        ),
                    ),
            );
        }
        card.child(
            text(
                "Open music.youtube.com signed in, open the browser's Network tab, reload the page, then copy the whole Cookie request header.",
                font(12.5, TEXT_SECONDARY).line_height(1.35).lines(3),
            ),
        )
        .child(field)
        .child(
            row()
                .gap(8.0)
                .child(action_pill(ui, id("yt-paste"), "Paste", false, false))
                .child(action_pill(ui, id("yt-connect"), label, false, true)),
        )
    };

    let mut page = col()
        .w_full()
        .child(back_button(ui, id("int-back"), "Integrations"))
        .child(page_title("YouTube Music"))
        .child(body);
    if signed_in {
        page = page.child(yt_sync_section(shell, ui));
    }
    page.child_opt(error.map(|message| text(message, font(12.5, TEXT_SECONDARY)).margin(10.0, 0.0, 0.0, 0.0)))
        .child(
            text(
                "The cookie is a full Google session. It stays on this computer, and Disconnect deletes it.",
                font(12.0, TEXT_TERTIARY),
            )
            .margin(12.0, 0.0, 0.0, 6.0),
        )
}

// an explicit two-way pass, linked by playlist id so running it again only adds what's missing
fn yt_sync_section<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let syncing = shell.settings_ui.integrations.yt_syncing;
    let push = ui.clicked(id("yt-push"));
    let pull = ui.clicked(id("yt-pull"));
    if (push || pull) && !syncing {
        shell.settings_ui.integrations.yt_syncing = true;
        shell.settings_ui.integrations.yt_sync_note = None;
        if push {
            shell.backend.yt_sync_push();
        } else {
            shell.backend.yt_sync_pull();
        }
    }
    let linked = shell.settings_ui.integrations.yt_linked;
    let line = match linked {
        0 => "No playlists linked yet".to_string(),
        1 => "1 playlist linked".to_string(),
        n => format!("{n} playlists linked"),
    };
    let note = shell.settings_ui.integrations.yt_sync_note.clone();
    let push_label = if syncing { "Syncing..." } else { "Push local playlists" };
    let pull_label = if syncing { "Syncing..." } else { "Pull YouTube Music playlists" };
    col()
        .w_full()
        .gap(10.0)
        .child(section_title("Library sync"))
        .child(text(line, font(13.5, TEXT_SECONDARY)))
        .child(
            row()
                .gap(8.0)
                .child(action_pill(ui, id("yt-push"), push_label, false, false))
                .child(action_pill(ui, id("yt-pull"), pull_label, false, false)),
        )
        .child(text(
            "Playlists are linked by ID; same-name copies may duplicate on the first sync. Additions to linked playlists sync both ways, removals aren't propagated, and each playlist is capped at 1000 songs.",
            font(12.0, TEXT_TERTIARY).lines(4),
        ))
        .child_opt(note.map(|note| text(note, font(12.5, TEXT_SECONDARY).lines(3))))
}

// what the youtube music account answered, kept on the page and never carrying the cookie itself
pub(super) fn accept_account(shell: &mut Shell, news: crate::backend::AccountNews) {
    use crate::backend::AccountNews;
    let mut toast = None;
    let refresh = {
        let f = &mut shell.settings_ui.integrations;
        f.yt_checking = false;
        f.yt_brave_checking = false;
        match news {
            AccountNews::Status(info) => {
                f.yt_error = None;
                f.yt_expired = false;
                match info {
                    Some(info) => {
                        f.yt_name = Some(info.name);
                        f.yt_handle = info.handle;
                    }
                    None => {
                        f.yt_name = None;
                        f.yt_handle = None;
                    }
                }
                false
            }
            AccountNews::Connected(info) => {
                f.yt_error = None;
                f.yt_expired = false;
                f.yt_cookie.clear();
                f.yt_name = Some(info.name.clone());
                f.yt_handle = info.handle;
                toast = Some(format!("YouTube Music connected as {}.", info.name));
                true
            }
            AccountNews::BraveConnected { info, profile } => {
                f.yt_error = None;
                f.yt_expired = false;
                f.yt_cookie.clear();
                f.yt_name = Some(info.name.clone());
                f.yt_handle = info.handle;
                toast = Some(format!("Signed in as {} from Brave ({}).", info.name, profile));
                true
            }
            AccountNews::Expired(message) => {
                f.yt_expired = true;
                f.yt_error = Some(message.clone());
                toast = Some(message);
                false
            }
            AccountNews::Failed(message) => {
                f.yt_expired = false;
                f.yt_error = Some(message.clone());
                toast = Some(message);
                false
            }
            AccountNews::Disconnected => {
                f.yt_error = None;
                f.yt_expired = false;
                f.yt_cookie.clear();
                f.yt_name = None;
                f.yt_handle = None;
                toast = Some("YouTube Music disconnected.".to_string());
                true
            }
        }
    };
    if let Some(message) = toast {
        shell.toast(message);
    }
    if refresh {
        shell.backend.home();
        shell.backend.library();
    }
}

// what a playlist sync run answered, kept on the page above the account note
pub(super) fn accept_sync(shell: &mut Shell, news: crate::backend::SyncNews) {
    use crate::backend::SyncNews;
    let mut toast = None;
    let mut failed = false;
    let refresh = {
        let f = &mut shell.settings_ui.integrations;
        match news {
            SyncNews::Status(linked) => {
                f.yt_linked = linked;
                false
            }
            SyncNews::Done { message, linked } => {
                f.yt_syncing = false;
                f.yt_linked = linked;
                f.yt_sync_note = Some(message.clone());
                toast = Some(message);
                true
            }
            SyncNews::Failed(message) => {
                f.yt_syncing = false;
                f.yt_sync_note = Some(message.clone());
                toast = Some(message);
                failed = true;
                false
            }
        }
    };
    if let Some(message) = toast {
        shell.toast(message);
    }
    if failed {
        // a partial run still links what it finished, so the count has to catch up
        shell.backend.yt_sync_status();
    }
    if refresh {
        shell.backend.home();
        shell.backend.library();
    }
}

// what the sign-ins answered, saved into settings
pub(super) fn accept(shell: &mut Shell, news: crate::backend::IntegrationNews) {
    use crate::backend::IntegrationNews;
    match news {
        IntegrationNews::LastfmSignedIn { user, session } => {
            shell.settings_ui.integrations.lastfm_waiting = false;
            set_pref(&mut shell.settings, &["integrations", "lastfm", "session"], json!(session));
            set_pref(&mut shell.settings, &["integrations", "lastfm", "user"], json!(user.clone()));
            shell.backend.update_settings(shell.settings.clone());
            shell.toast(format!("Last.fm connected as {user}."));
        }
        IntegrationNews::LastfmFailed(message) => {
            shell.settings_ui.integrations.lastfm_waiting = false;
            shell.toast(message);
        }
        IntegrationNews::ListenbrainzChecked(result) => {
            shell.settings_ui.integrations.lb_checking = false;
            match result {
                Ok(user) => {
                    let token = shell.settings_ui.integrations.lb_token.trim().to_string();
                    set_pref(&mut shell.settings, &["integrations", "listenbrainz", "token"], json!(token));
                    set_pref(&mut shell.settings, &["integrations", "listenbrainz", "user"], json!(user.clone()));
                    shell.backend.update_settings(shell.settings.clone());
                    shell.toast(format!("ListenBrainz connected as {user}."));
                }
                Err(message) => shell.toast(message),
            }
        }
        IntegrationNews::ScrobbleFailed(site) => shell.integrations.last_error = Some(site),
    }
}

#[allow(dead_code)]
fn _uses(_: &Backend) {}
