//! The full player as a sheet that a finger pulls up out of the bottom bar and down again: the full screen lyrics
//! view with its cover, drawn over the page while it moves. The cover grows out of the bar's into its place. A mouse
//! opens and closes it at once, as before.

use egui::{Color32, Context, Id, Rect, UiBuilder, Vec2, lerp, vec2};

use crate::app::App;
use crate::model::Action;
use crate::motion::glide::{self, Glide};
use crate::touch::{
    axis::{self, Phase},
    swipe,
};

/// How long the sheet takes for the whole way, in seconds.
const GLIDE: f32 = 0.28;

#[derive(Clone, Copy, Default)]
struct Sheet {
    /// How far open it stands, from 0 to 1.
    at: f32,
    /// What the app said in the last frame.
    open: bool,
    /// Where a finger took it.
    held: Option<f32>,
    /// On its way after the finger is gone, and whether it opens.
    going: Option<(Glide, bool)>,
}

fn sheet_id() -> Id {
    Id::unique("player-sheet")
}

fn load(ctx: &Context) -> Option<Sheet> {
    ctx.data(|data| data.get_temp(sheet_id()))
}

#[cfg(test)]
pub(super) fn at(ctx: &Context) -> f32 {
    load(ctx).map_or(0.0, |sheet| sheet.at)
}

fn store(ctx: &Context, sheet: Sheet) {
    ctx.data_mut(|data| data.insert_temp(sheet_id(), sheet));
}

/// Sends the sheet up or down from where it is, on from `speed` in sheets a second.
fn go(app: &mut App, ctx: &Context, sheet: &mut Sheet, open: bool, speed: f32) {
    if open && app.lyrics_fullscreen.is_none() {
        // Its words are there when it is.
        app.request_lyrics();
    }
    let to = if open { 1.0 } else { 0.0 };
    let seconds = crate::motion::seconds(ctx, GLIDE);
    sheet.going = Some((Glide::thrown(sheet.at, to, speed, seconds, glide::now(ctx)), open));
    ctx.request_repaint();
}

/// Open the full player from the bottom bar, or close it.
pub(crate) fn toggle(app: &mut App, ctx: &Context, open: bool) {
    if !crate::touch::active(ctx) {
        app.actions.push(Action::SetLyricsFullscreen(open));
        return;
    }
    let mut sheet = load(ctx).unwrap_or_default();
    if sheet.going.map_or(sheet.open, |(_, to)| to) == open {
        return;
    }
    let speed = sheet.going.map_or(0.0, |(glide, _)| glide.speed());
    go(app, ctx, &mut sheet, open, speed);
    store(ctx, sheet);
}

/// How far open the full player is, from 0 to 1, for a view `height` tall. Changes the view once it has arrived.
pub(super) fn place(app: &mut App, ctx: &Context, height: f32) -> f32 {
    let open = app.lyrics_fullscreen.is_some();
    let rest = if open { 1.0 } else { 0.0 };
    let mut sheet = load(ctx).unwrap_or(Sheet { at: rest, open, ..Sheet::default() });
    if sheet.open != open {
        sheet.open = open;
        // Something else opened or closed it, such as a link to a page.
        if sheet.at != rest && glide::lively(ctx) && sheet.going.is_none_or(|(_, to)| to != open) {
            go(app, ctx, &mut sheet, open, 0.0);
        }
    }
    if let Some(finger) = axis::sheet(ctx) {
        // A finger takes over from a glide, where it is.
        let from = *sheet.held.get_or_insert(sheet.at);
        sheet.at = swipe::opened(finger, height, from);
        sheet.going = None;
        if finger.phase != Phase::Follow {
            sheet.held = None;
            let stays = swipe::stays_open(finger, height, open, from);
            go(app, ctx, &mut sheet, stays, -finger.speed.y / height.max(1.0));
        }
        store(ctx, sheet);
        return sheet.at;
    }
    sheet.held = None;
    if let Some((mut glide, to)) = sheet.going {
        sheet.at = glide.step(glide::now(ctx)).clamp(0.0, 1.0);
        sheet.going = (!glide.over()).then_some((glide, to));
        if sheet.going.is_some() {
            ctx.request_repaint();
        } else if to != open {
            if to {
                // Closing it leads back to the page as it was, without a panel of lyrics beside it.
                app.lyrics_panel_before = Some(app.show_lyrics_panel);
            }
            app.actions.push(Action::SetLyricsFullscreen(to));
        }
    } else {
        sheet.at = rest;
    }
    store(ctx, sheet);
    sheet.at
}

/// The large cover's place in the sheet, and where the bar has its own.
#[derive(Clone)]
struct Covers {
    pass: u64,
    small: Option<Rect>,
    large: Option<(Rect, Option<String>)>,
    /// The sheet is on its way, so the cover flies.
    flying: bool,
}

fn covers<R>(ctx: &Context, use_it: impl FnOnce(&mut Covers) -> R) -> R {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let covers = data.get_temp_mut_or_insert_with(Id::unique("player-sheet-covers"), || Covers {
            pass,
            small: None,
            large: None,
            flying: false,
        });
        if covers.pass != pass {
            *covers = Covers { pass, small: None, large: None, flying: false };
        }
        use_it(covers)
    })
}

/// The bar has drawn its cover here.
pub(super) fn small_cover(ctx: &Context, rect: Rect) {
    covers(ctx, |covers| covers.small = Some(rect));
}

/// The sheet wants its cover here. Says whether it is on its way there, and then draws it by itself.
pub(super) fn large_cover(ctx: &Context, rect: Rect, url: Option<&str>) -> bool {
    covers(ctx, |covers| {
        covers.large = Some((rect, url.map(str::to_string)));
        covers.flying && covers.small.is_some()
    })
}

/// How strong the shadow of the large cover is: it settles once the cover is there.
pub(super) fn cover_shadow(ui: &egui::Ui, cover: Rect, radius: f32, there: bool) {
    let ctx = ui.ctx();
    let id = Id::unique("player-cover-shadow");
    let to = if there { 1.0 } else { 0.0 };
    let strength = if glide::lively(ctx) { glide::toward(ctx, id, to, 0.2) } else { to };
    if strength > 0.0 {
        let shadow = egui::epaint::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha((140.0 * strength) as u8),
        };
        ui.painter().add(shadow.as_shape(cover, radius));
    }
}

/// Draw the full player over `view`, as far up as `place` says.
pub(super) fn show(app: &mut App, ui: &mut egui::Ui, view: Rect, place: f32) {
    let mut sheet = ui.new_child(UiBuilder::new().max_rect(view).scope_id(Id::unique("player-sheet")));
    sheet.set_clip_rect(view.intersect(ui.clip_rect()));
    covers(ui.ctx(), |covers| covers.flying = place < 1.0);
    let from = swipe::mark(&sheet);
    super::lyrics::fullscreen(app, &mut sheet);
    if place >= 1.0 {
        return;
    }
    let below = vec2(0.0, view.height() * (1.0 - place));
    swipe::moved(ui, view.intersect(ui.clip_rect()), from, below);
    // A finger can catch it anywhere on its way, and not the page behind it.
    let (catch, shown) = (Id::unique("player-sheet-catch"), view.translate(below).intersect(view));
    if shown.is_positive() {
        ui.interact(shown, catch, egui::Sense::drag());
        axis::target(ui, catch, shown, true);
    }
    let covers = covers(ui.ctx(), |covers| covers.clone());
    if let (Some(small), Some((large, url))) = (covers.small, covers.large) {
        let rect = glide::between(small, large, place);
        let radius = lerp(6.0..=10.0, place);
        cover_shadow(ui, rect, radius, false);
        super::widgets::paint_cover_with_thumbnail(
            ui,
            &crate::theme::Palette::dark(),
            super::widgets::CoverSources {
                requested: url.as_deref(),
                made_for: Some(Vec2::splat(large.width())),
                ..Default::default()
            },
            rect,
            radius,
            crate::theme::Icon::Music,
            Some(app.backend.art()),
        );
    }
}
