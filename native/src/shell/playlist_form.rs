// the phone's create and edit playlist sheet (CreatePlaylistDialog.kt, PlaylistForm.kt), a carousel of covers, then the title and what it's about

use super::sheet::{panel, scrim, TILE};
use super::Shell;
use crate::backend::{CoverPick, PlaylistEdit};
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::pages::artwork::{self, Art, CoverChoice, CoverStyle, Shape};
use crate::pages::library::parse_cover_choice;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, row, text, Curve, Ui};
use crate::widgets::{bounce, hover, text_field, TextFieldOpts};
use mochy_core::library::LibrarySource;
use mochy_core::youtube::models::SongItem;
use std::path::PathBuf;

const WIDTH: f32 = 400.0;
const PAD: f32 = 18.0;
const HEAD_H: f32 = 36.0;
const CARD: f32 = 176.0;
const CARD_GAP: f32 = 14.0;
const LABEL_H: f32 = 16.0;
const FIELD_H: f32 = 44.0;
const BUTTON_H: f32 = 46.0;
const HEIGHT: f32 = PAD * 2.0 + HEAD_H + 14.0 + CARD + 18.0 + (LABEL_H + 6.0 + FIELD_H) * 2.0 + 14.0 + 18.0 + BUTTON_H;

// the phone's name for a playlist that hasn't got one yet, drawn on the style covers
const UNTITLED: &str = "My playlist";

#[derive(Default)]
pub(crate) struct PlaylistForm {
    open: bool,
    // the playlist being changed, or none while a new one is made
    editing: bool,
    // the playlist's id, picked up front for a new one so its drawn cover looks the same once it's saved
    id: String,
    // the songs a new playlist is made for
    songs: Vec<SongItem>,
    // the cover the drawn styles take their colours from, the top song's
    artwork: Option<String>,
    name: String,
    description: String,
    // which card rests in the middle, your own picture first and then the drawn styles
    card: usize,
    picture: Option<PathBuf>,
    // the picture an edited playlist already has, shown on the first card until another is picked
    existing_picture: Option<String>,
    // an edit keeps the cover it has until a card is picked, so saving never swaps it by accident
    touched: bool,
    // a playlist on youtube music has no local cover or cover picking
    remote: bool,
    // whether the description was typed in, so a rename never sends a cleared description by accident
    about_touched: bool,
}

impl PlaylistForm {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    // the picture the file picker came back with, which the first card now shows
    pub fn picked(&mut self, path: PathBuf) {
        if self.open {
            self.picture = Some(path);
            self.card = 0;
            self.touched = true;
        }
    }
}

// a new playlist, made with these songs already in it, opening on the first drawn style like the phone
pub(super) fn open_new(shell: &mut Shell, songs: Vec<SongItem>) {
    shell.sheet.close();
    let artwork = songs.first().map(|s| s.thumbnail.clone()).filter(|t| !t.is_empty());
    shell.playlist_form = PlaylistForm { open: true, id: mochy_core::library::new_playlist_id(), songs, artwork, card: 1, touched: true, ..PlaylistForm::default() };
}

// one of yours, with its name, description and cover as they are now
pub(super) fn open_edit(shell: &mut Shell, playlist_id: &str) {
    let Some(summary) = shell.library.snapshot().and_then(|s| s.playlists.iter().find(|p| p.id == playlist_id)).cloned() else { return };
    shell.sheet.close();
    let (card, existing_picture) = match parse_cover_choice(summary.cover.as_deref()) {
        Some(CoverChoice::Generated(style)) => (CoverStyle::ALL.iter().position(|s| *s == style).map_or(1, |i| i + 1), None),
        Some(CoverChoice::Picked(path)) => (0, Some(path)),
        None => (1, None),
    };
    shell.playlist_form = PlaylistForm {
        open: true,
        editing: true,
        id: summary.id,
        artwork: summary.covers.first().cloned(),
        name: summary.name,
        description: summary.description.unwrap_or_default(),
        card,
        existing_picture,
        ..PlaylistForm::default()
    };
}

// a new playlist on youtube music, made with these songs and no cover work
pub(super) fn open_new_yt(shell: &mut Shell, songs: Vec<SongItem>) {
    shell.sheet.close();
    shell.playlist_form = PlaylistForm {
        open: true,
        remote: true,
        songs,
        ..PlaylistForm::default()
    };
}

// one of the account's youtube music playlists, renaming and describing only
pub(super) fn open_edit_yt(shell: &mut Shell, playlist_id: &str) {
    let Some(summary) = shell
        .library
        .snapshot()
        .filter(|s| s.source == LibrarySource::YouTubeMusic)
        .and_then(|s| s.playlists.iter().find(|p| p.id == playlist_id))
        .cloned()
    else {
        return;
    };
    shell.sheet.close();
    shell.playlist_form = PlaylistForm {
        open: true,
        remote: true,
        editing: true,
        id: summary.id,
        name: summary.name,
        description: summary.description.unwrap_or_default(),
        about_touched: false,
        ..PlaylistForm::default()
    };
}

// makes or saves the playlist and puts the sheet away
fn submit(shell: &mut Shell) {
    let form = std::mem::take(&mut shell.playlist_form);
    let name = form.name.trim().to_string();
    if name.is_empty() {
        shell.playlist_form = form;
        return;
    }
    if form.remote {
        if form.editing {
            // only a description the user actually typed is sent, so a rename keeps the old one
            let description = form.about_touched.then(|| form.description.trim().to_string());
            shell.backend.yt_playlist_edit(form.id, name, description);
        } else {
            shell.backend.yt_playlist_create(name, form.description.trim().to_string(), form.songs);
        }
        return;
    }
    let description = Some(form.description.trim().to_string()).filter(|d| !d.is_empty());
    // the picture card with nothing picked leaves the cover to the songs, like the phone
    let cover = match (form.touched, form.card) {
        (false, _) => None,
        (true, 0) => form.picture.map(CoverPick::Picture),
        (true, card) => CoverStyle::ALL.get(card - 1).map(|s| CoverPick::Style(s.key().to_string())),
    };
    let edit = if form.editing {
        PlaylistEdit::Edit { id: form.id, name, description, cover }
    } else {
        PlaylistEdit::Create { id: form.id, name, description, cover, songs: form.songs }
    };
    shell.backend.playlist(edit);
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, scale: f32) {
    let showing = shell.playlist_form.open;
    let open = ui.flag(id("playlist-form"), showing, if showing { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("pf-scrim")) || ui.clicked(id("pf-close")) {
        shell.playlist_form.open = false;
    }
    let remote = shell.playlist_form.remote;
    let editing = shell.playlist_form.editing;
    if !remote {
        let cards = CoverStyle::ALL.len() + 1;
        if let Some(i) = (0..cards).find(|i| ui.clicked(id_at("pf-card", *i))) {
            let form = &shell.playlist_form;
            let has_picture = form.picture.is_some() || form.existing_picture.is_some();
            // the picture card asks for a picture when it has none, or when it's already the one picked
            if i == 0 && (form.card == 0 || !has_picture) {
                shell.backend.pick_picture();
            }
            shell.playlist_form.card = i;
            shell.playlist_form.touched = true;
        }
    }

    let (name_field, _, name_done) = text_field(ui, id("pf-name"), &mut shell.playlist_form.name, TextFieldOpts { placeholder: "Name your playlist", max_len: 60, height: FIELD_H, radius: 16.0, ..TextFieldOpts::default() });
    let (about_field, about_changed, about_done) = text_field(ui, id("pf-about"), &mut shell.playlist_form.description, TextFieldOpts { placeholder: "What is it about?", max_len: 200, height: FIELD_H, radius: 16.0, ..TextFieldOpts::default() });
    if about_changed {
        shell.playlist_form.about_touched = true;
    }
    let ready = !shell.playlist_form.name.trim().is_empty();
    if ready && (name_done || about_done || ui.clicked(id("pf-save"))) {
        submit(shell);
    }

    let head_title = match (remote, editing) {
        (true, true) => "Edit YouTube Music playlist",
        (true, false) => "New YouTube Music playlist",
        (false, true) => "Edit playlist",
        (false, false) => "New playlist",
    };
    let save_label = match (remote, editing) {
        (true, false) => "Create on YouTube Music",
        (false, false) => "Create playlist",
        _ => "Save",
    };

    scrim(ui, scene, text_system, id("pf-scrim"), open, w, h);

    let label = |words: &'static str| text(words, bold(12.5, TEXT_SECONDARY)).h(LABEL_H).margin(0.0, 0.0, 6.0, 4.0);
    let close = id("pf-close");
    let close_lit = hover(ui, close);
    let head = row()
        .h(HEAD_H)
        .align_center()
        .justify_between()
        .child(text(head_title, bold(17.0, TEXT)))
        .child(row().id(close).size(32.0, 32.0).radius(16.0).center().bg(Color::WHITE.with_alpha(0.08 + 0.08 * close_lit)).child(icon("close", 13.0, TEXT)));
    let save = id("pf-save");
    let save_lit = if ready { hover(ui, save) } else { 0.0 };
    let press = bounce(ui, save, 1.0, 0.97);
    let button = row()
        .id(save)
        .h(BUTTON_H)
        .radius(BUTTON_H / 2.0)
        .center()
        .bg(if ready { Color::WHITE.with_alpha(0.9 + 0.1 * save_lit) } else { TILE })
        .scale(press)
        .child(text(save_label, bold(14.0, if ready { Color::BLACK } else { Color::WHITE.with_alpha(0.4) })));

    let form = &shell.playlist_form;
    let title = if form.name.trim().is_empty() { UNTITLED.to_string() } else { form.name.trim().to_string() };
    let (seed, artwork_url, card) = (form.id.clone(), form.artwork.clone(), form.card);
    let picture = form.picture.as_ref().map(|p| p.to_string_lossy().into_owned()).or_else(|| form.existing_picture.clone());

    let mut body = col().w_full().child(head);
    // a youtube music playlist has no local cover to pick, so the carousel and its space stay out
    if !remote {
        let strip_w = WIDTH - PAD * 2.0;
        let slide = ui.anim(id("pf-slide"), strip_w * 0.5 - CARD * 0.5 - card as f32 * (CARD + CARD_GAP), 0.32, Curve::Ios);
        let mut covers = shell.covers(scale);
        let mut strip = row().gap(CARD_GAP).offset(slide, 0.0);
        for i in 0..CoverStyle::ALL.len() + 1 {
            let me = id_at("pf-card", i);
            let lit = hover(ui, me);
            let focus = ui.anim(id_at("pf-card-focus", i), if i == card { 1.0 } else { 0.0 }, 0.28, Curve::Ios);
            let face = match (i, picture.as_deref()) {
                (0, Some(path)) => artwork::artwork(&mut covers, Art::Custom(path), Shape::Rounded(18.0), CARD, CARD),
                (0, None) => col()
                    .size(CARD, CARD)
                    .radius(18.0)
                    .center()
                    .gap(10.0)
                    .bg(TILE)
                    .stroke(1.5, Color::WHITE.with_alpha(0.16))
                    .child(row().size(44.0, 44.0).radius(22.0).center().bg(Color::WHITE.with_alpha(0.12)).child(icon("plus", 17.0, TEXT)))
                    .child(text("Your own picture", font(12.5, TEXT_SECONDARY))),
                (i, _) => artwork::artwork(&mut covers, Art::Generated { style: CoverStyle::ALL[i - 1], title: &title, seed: &seed, artwork: artwork_url.as_deref() }, Shape::Rounded(18.0), CARD, CARD),
            };
            strip = strip.child(div().id(me).size(CARD, CARD).no_shrink().scale(0.86 + 0.14 * focus + 0.02 * lit).opacity(0.5 + 0.5 * focus).child(face));
        }
        drop(covers);
        body = body.child(div().h(CARD).margin(14.0, 0.0, 18.0, 0.0).clip().child(strip));
    }
    body = body
        .child(label("Playlist title"))
        .child(name_field)
        .child(label("Description").margin(14.0, 0.0, 6.0, 4.0))
        .child(about_field)
        .child(div().h(18.0))
        .child(button);

    let height = if remote { HEIGHT - (CARD + 14.0 + 18.0) } else { HEIGHT };
    let rect = Rect::new(((w - WIDTH) * 0.5).max(16.0), ((h - height) * 0.5).max(16.0), WIDTH, height);
    ui.render(scene, text_system, panel(id("pf-panel"), open, 0.0, WIDTH, height, PAD).child(body), rect);
}
