//! The full player as a sheet that a finger pulls up out of the bottom bar and down again: the full screen lyrics
//! view with its cover, drawn over the page while it moves. A mouse opens and closes it at once, as before.

use egui::{Context, Id, Rect, UiBuilder, vec2};

use crate::app::App;
use crate::model::Action;
use crate::touch::{
    axis::{self, Phase},
    swipe,
};

/// How long the sheet takes for the whole way, in seconds.
const GLIDE: f32 = 0.28;

/// The sheet on its way after the finger is gone.
#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    open: bool,
    since: f64,
}

fn glide_id() -> Id {
    Id::unique("player-sheet-glide")
}

fn start(app: &mut App, ctx: &Context, from: f32, open: bool) {
    if open && app.lyrics_fullscreen.is_none() {
        // Its words are there when it is.
        app.request_lyrics();
    }
    let since = ctx.input(|input| input.time);
    ctx.data_mut(|data| data.insert_temp(glide_id(), Glide { from, open, since }));
    ctx.request_repaint();
}

/// Open the full player from the bottom bar.
pub(crate) fn open(app: &mut App, ctx: &Context) {
    if app.lyrics_fullscreen.is_none() {
        start(app, ctx, 0.0, true);
    }
}

/// How far open the full player is, from 0 to 1, for a view `height` tall. Changes the view once it has arrived.
pub(super) fn place(app: &mut App, ctx: &Context, height: f32) -> f32 {
    let open = app.lyrics_fullscreen.is_some();
    let rest = if open { 1.0 } else { 0.0 };
    if let Some(finger) = axis::sheet(ctx) {
        let at = swipe::opened(finger, height, open);
        if finger.phase == Phase::Follow {
            // A finger takes over from a glide.
            ctx.data_mut(|data| data.remove::<Glide>(glide_id()));
        } else {
            start(app, ctx, at, swipe::stays_open(finger, height, open));
        }
        return at;
    }
    let Some(glide) = ctx.data(|data| data.get_temp::<Glide>(glide_id())) else {
        return rest;
    };
    let to = if glide.open { 1.0 } else { 0.0 };
    let took = (ctx.input(|input| input.time) - glide.since) as f32;
    let part = (took / crate::motion::seconds(ctx, GLIDE).max(0.001)).min(1.0);
    if part < 1.0 {
        ctx.request_repaint();
        return to + (glide.from - to) * (1.0 - part).powi(3);
    }
    ctx.data_mut(|data| data.remove::<Glide>(glide_id()));
    if glide.open != open {
        if glide.open {
            // Closing it leads back to the page as it was, without a panel of lyrics beside it.
            app.lyrics_panel_before = Some(app.show_lyrics_panel);
        }
        app.actions.push(Action::SetLyricsFullscreen(glide.open));
    }
    to
}

/// Draw the full player over `view`, as far up as `place` says.
pub(super) fn show(app: &mut App, ui: &mut egui::Ui, view: Rect, place: f32) {
    let mut sheet = ui.new_child(UiBuilder::new().max_rect(view).scope_id(Id::unique("player-sheet")));
    sheet.set_clip_rect(view.intersect(ui.clip_rect()));
    let from = swipe::mark(&sheet);
    super::lyrics::fullscreen(app, &mut sheet);
    if place < 1.0 {
        swipe::moved(ui, view.intersect(ui.clip_rect()), from, vec2(0.0, view.height() * (1.0 - place)));
    }
}
