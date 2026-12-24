//! What enters and leaves: pages, side panels, menus and the like, and the cover that travels between a card and its
//! page. What leaves is not drawn anew: its last picture, the shapes egui already has, moves away and fades. All of it
//! only under a finger and unless less motion is asked for (`glide::lively`).

use std::sync::Arc;

use egui::epaint::{ClippedShape, TextureManager, mutex::RwLock};
use egui::{Color32, Context, CornerRadius, Id, LayerId, Order, Rect, Shape, TextureId, Ui, Vec2, layers::ShapeIdx, vec2};

use crate::app::App;
use crate::motion::glide::{self, Glide};
use crate::touch::swipe;

/// How far a page moves while it fades in, in points.
const PAGE_WAY: f32 = 36.0;
/// How far a menu does.
const MENU_WAY: f32 = 8.0;
/// Cards that a page was opened from, for the way back.
const CARDS_KEPT: usize = 24;

/// The last shapes of something that is gone. Cheap to clone.
pub(super) type Picture = Arc<Copied>;

/// Copied shapes and a hold on the textures in them: whoever made a cover or an icon may let go of it meanwhile, and it
/// would be missing at once.
pub(super) struct Copied {
    shapes: Vec<ClippedShape>,
    textures: Vec<TextureId>,
    keeper: Arc<RwLock<TextureManager>>,
}

impl Copied {
    fn new(ctx: &Context, shapes: Vec<ClippedShape>) -> Picture {
        fn collect(shape: &Shape, into: &mut Vec<TextureId>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, into)),
                shape => into.push(shape.texture_id()),
            }
        }
        let mut textures = Vec::new();
        shapes.iter().for_each(|shape| collect(&shape.shape, &mut textures));
        textures.sort_unstable();
        textures.dedup();
        let keeper = ctx.tex_manager();
        {
            let mut keeper = keeper.write();
            // The first one is that of the letters, which always stays.
            textures.retain(|id| *id != TextureId::default() && keeper.meta(*id).is_some());
            textures.iter().for_each(|id| keeper.retain(*id));
        }
        Arc::new(Self { shapes, textures, keeper })
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        let mut keeper = self.keeper.write();
        self.textures.iter().for_each(|id| keeper.free(*id));
    }
}

/// Something drawn in this frame: where its shapes are.
#[derive(Clone, Debug)]
struct Drawn {
    key: String,
    layer: LayerId,
    from: ShapeIdx,
    to: ShapeIdx,
    rect: Rect,
}

/// The picture of something that is gone, on its way out.
#[derive(Clone)]
struct Leaving {
    picture: Picture,
    rect: Rect,
    /// How far it goes until it is gone, and whether it fades.
    way: Vec2,
    fades: bool,
    glide: Glide,
}

/// A place a cover is drawn at.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    url: String,
    rect: Rect,
    radius: f32,
}

/// A cover on its way from a card to the page it opens, or back.
#[derive(Clone)]
struct Flight {
    from: Place,
    /// Where it goes: known once the page has been drawn.
    to: Option<Place>,
    /// Back to the card that was here.
    card: Option<Rect>,
}

#[derive(Clone, Default)]
struct Stage {
    pass: u64,
    page: Option<Drawn>,
    /// The page on show.
    key: Option<String>,
    /// The step in the history, to tell back from forward.
    step: usize,
    panels: Vec<Drawn>,
    old_page: Option<Leaving>,
    old_panels: Vec<Leaving>,
    old_rows: Vec<Leaving>,
    /// Which way the page comes in: from the right, or going back from the left.
    way: f32,
    /// The card touched in this frame.
    touched: Option<Place>,
    /// The page's own large cover as drawn in this frame.
    hero: Option<Place>,
    /// Where that cover and its shadow are among the shapes.
    hero_shapes: Option<(ShapeIdx, ShapeIdx)>,
    /// The cards that pages were opened from.
    cards: Vec<(String, Place)>,
    flight: Option<Flight>,
    /// The open menus and dialogs, and how far each falls when it goes.
    menus: Vec<(LayerId, Picture, f32)>,
    old_menus: Vec<Leaving>,
    /// What stands for something that loads, on which page and in which frame.
    placeholders: Vec<(u64, Option<String>, Picture, Rect)>,
}

fn stage<R>(ctx: &Context, use_it: impl FnOnce(&mut Stage) -> R) -> R {
    ctx.data_mut(|data| use_it(data.get_temp_mut_or_default(Id::unique("stage"))))
}

fn page_id() -> Id {
    Id::unique("stage-page")
}

fn flight_id() -> Id {
    Id::unique("stage-flight")
}

pub(super) fn picture(ctx: &Context, layer: LayerId, from: ShapeIdx, to: ShapeIdx) -> Picture {
    picture_without(ctx, layer, from, to, None)
}

fn picture_without(
    ctx: &Context,
    layer: LayerId,
    from: ShapeIdx,
    to: ShapeIdx,
    without: Option<(ShapeIdx, ShapeIdx)>,
) -> Picture {
    let left_out = |at: usize| without.is_some_and(|(from, to)| (from.0..to.0).contains(&at));
    let shapes = ctx.graphics(|graphics| {
        let shapes = graphics.get(layer).map(|list| {
            let shapes = list.all_entries().enumerate().skip(from.0).take(to.0.saturating_sub(from.0));
            let shapes = shapes.filter(|(at, _)| !left_out(*at)).map(|(_, shape)| shape);
            // What another program draws, such as a visualizer, cannot be kept.
            let shapes = shapes.filter(|shape| !matches!(shape.shape, Shape::Noop | Shape::Callback(_)));
            shapes.cloned().collect()
        });
        shapes.unwrap_or_default()
    });
    Copied::new(ctx, shapes)
}

/// Paints a picture into `layer`, moved and faded, and never outside `clip`.
pub(super) fn paint(ctx: &Context, layer: LayerId, picture: &Picture, clip: Rect, by: Vec2, opacity: f32) {
    let scale = ctx.pixels_per_point();
    let by = egui::emath::TSTransform::from_translation((by * scale).round() / scale);
    ctx.graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for shape in &picture.shapes {
            let mut shape = shape.clone();
            shape.transform(by);
            shape.clip_rect = shape.clip_rect.intersect(clip);
            if !shape.clip_rect.is_positive() {
                continue;
            }
            if opacity < 1.0 {
                glide::fade(&mut shape.shape, opacity);
            }
            let at = list.add(shape.clip_rect, Shape::Noop);
            list.mutate_shape(at, |place| *place = shape);
        }
    });
}

/// Lets what leaves go on, paints it, and drops what is gone.
fn leave(ctx: &Context, layer: LayerId, leaving: &mut Vec<Leaving>) {
    let now = glide::now(ctx);
    leaving.retain_mut(|old| {
        let at = old.glide.step(now);
        if old.glide.over() {
            return false;
        }
        paint(ctx, layer, &old.picture, old.rect, old.way * at, if old.fades { 1.0 - at } else { 1.0 });
        true
    });
    if !leaving.is_empty() {
        ctx.request_repaint();
    }
}

fn leaves(ctx: &Context, picture: Picture, rect: Rect, way: Vec2, fades: bool) -> Leaving {
    let seconds = crate::motion::seconds(ctx, glide::LEAVE);
    Leaving { picture, rect, way, fades, glide: Glide::new(0.0, 1.0, seconds, glide::now(ctx)) }
}

/// Shows the page `key`, which moves in when it is another one than in the last frame.
pub(super) fn page<R>(ui: &mut Ui, key: &str, show: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    if !glide::lively(&ctx) {
        return show(ui);
    }
    let layer = ui.layer_id();
    let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    // The old one below the new one, so that neither covers more than its words and pictures.
    let old = stage(&ctx, |stage| stage.old_page.take());
    let mut old = Vec::from_iter(old);
    leave(&ctx, layer, &mut old);
    let way = stage(&ctx, |stage| {
        stage.old_page = old.pop();
        stage.way
    });
    let coming = glide::running(&ctx, page_id());
    stage(&ctx, |stage| stage.key = Some(key.to_string()));
    let from = swipe::mark(ui);
    let opacity = ui.opacity();
    if let Some(at) = coming {
        ui.multiply_opacity(at);
    }
    let shown = show(ui);
    ui.set_opacity(opacity);
    if let Some(at) = coming {
        swipe::moved(ui, rect, from, vec2(way * PAGE_WAY * (1.0 - at), 0.0));
    }
    let to = swipe::mark(ui);
    let pass = ctx.cumulative_pass_nr();
    stage(&ctx, |stage| {
        stage.pass = pass;
        stage.page = Some(Drawn { key: key.to_string(), layer, from, to, rect });
    });
    shown
}

/// Shows a side panel, on the right or the left, which slides in when it was not there before.
pub(super) fn panel(app: &mut App, ui: &mut Ui, key: &str, right: bool, show: impl FnOnce(&mut App, &mut Ui)) {
    let ctx = ui.ctx().clone();
    if !glide::lively(&ctx) {
        show(app, ui);
        return;
    }
    let id = Id::unique("stage-panel").with(key);
    let pass = ctx.cumulative_pass_nr();
    let seen = ctx.data_mut(|data| std::mem::replace(data.get_temp_mut_or(id, 0u64), pass));
    // Not when the page itself comes back into view, from under the full player.
    let page_was_there = stage(&ctx, |stage| stage.pass + 1 >= pass);
    if seen + 1 < pass && page_was_there {
        glide::begin(&ctx, id, glide::ENTER);
    }
    let before = ui.available_rect_before_wrap();
    let from = swipe::mark(ui);
    show(app, ui);
    let after = ui.available_rect_before_wrap();
    let rect = if right { before.with_min_x(after.right()) } else { before.with_max_x(after.left()) };
    if let Some(at) = glide::running(&ctx, id) {
        let side = if right { 1.0 } else { -1.0 };
        swipe::moved(ui, rect, from, vec2(side * rect.width() * (1.0 - at), 0.0));
    }
    let (layer, to) = (ui.layer_id(), swipe::mark(ui));
    stage(&ctx, |stage| stage.panels.push(Drawn { key: key.to_string(), layer, from, to, rect }));
}

/// Paints the panels and placeholders that leave, over the page that has their place already.
pub(super) fn old_panels(ui: &Ui) {
    let ctx = ui.ctx();
    loaded(ctx);
    let mut old = stage(ctx, |stage| std::mem::take(&mut stage.old_panels));
    leave(ctx, ui.layer_id(), &mut old);
    stage(ctx, |stage| stage.old_panels = old);
}

/// A row that a finger threw out goes on to the left and fades.
pub(super) fn thrown_out(ui: &Ui, from: ShapeIdx, rect: Rect) {
    let ctx = ui.ctx();
    let picture = picture(ctx, ui.layer_id(), from, swipe::mark(ui));
    let old = leaves(ctx, picture, rect, vec2(-rect.width() * 0.6, 0.0), true);
    stage(ctx, |stage| stage.old_rows.push(old));
}

/// Paints the rows on their way out. Call within the list they were in.
pub(super) fn old_rows(ui: &Ui) {
    let ctx = ui.ctx();
    let mut old = stage(ctx, |stage| std::mem::take(&mut stage.old_rows));
    leave(ctx, ui.layer_id(), &mut old);
    stage(ctx, |stage| stage.old_rows = old);
}

/// What was painted since `from` stands for something that loads. It fades over what comes in its place.
pub(super) fn placeholder(ui: &Ui, from: ShapeIdx) {
    let ctx = ui.ctx();
    if !glide::lively(ctx) {
        return;
    }
    let picture = picture(ctx, ui.layer_id(), from, swipe::mark(ui));
    let pass = ctx.cumulative_pass_nr();
    stage(ctx, |stage| {
        stage.placeholders.push((pass, stage.key.clone(), picture, ui.clip_rect()));
    });
}

/// Lets the placeholders leave that were there in the last frame and are not in this one.
fn loaded(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    let gone = stage(ctx, |stage| {
        let old = std::mem::take(&mut stage.placeholders);
        let (now, before): (Vec<_>, Vec<_>) = old.into_iter().partition(|(seen, ..)| *seen == pass);
        stage.placeholders = now;
        // A page that is left takes its own along, and one of several places may still load.
        let still = !stage.placeholders.is_empty();
        before.into_iter().filter(|(_, key, ..)| !still && *key == stage.key).collect::<Vec<_>>()
    });
    for (_, _, picture, clip) in gone {
        let old = leaves(ctx, picture, clip, Vec2::ZERO, true);
        stage(ctx, |stage| stage.old_panels.push(old));
    }
}

/// Call before anything is drawn.
pub(super) fn begin(ctx: &Context) {
    if !glide::lively(ctx) {
        // Nothing of it is kept once a mouse is used.
        ctx.data_mut(|data| data.remove::<Stage>(Id::unique("stage")));
        return;
    }
    stage(ctx, |stage| {
        stage.panels.clear();
        stage.page = None;
        stage.touched = None;
        (stage.hero, stage.hero_shapes) = (None, None);
    });
}

/// Call once the actions of a frame are applied, while its shapes are still there: takes the picture of what will not
/// be drawn again. `panels` are the ones that stay.
pub(crate) fn changed(app: &App, ctx: &Context) {
    if !glide::lively(ctx) {
        return;
    }
    let key = app.page().encode();
    let step = app.history_step();
    let stays = |panel: &str| match panel {
        "queue" => app.show_queue_panel,
        "lyrics" => app.show_lyrics_panel,
        "friends" => app.show_friends_panel,
        _ => true,
    };
    let (page, gone) = stage(ctx, |stage| {
        let page = stage.page.clone().filter(|page| page.key != key);
        (page, stage.panels.iter().filter(|panel| !stays(&panel.key)).cloned().collect::<Vec<_>>())
    });
    // One that takes the place of another only fades.
    let place_taken = app.show_queue_panel || app.show_lyrics_panel || app.show_friends_panel;
    for panel in gone {
        let picture = picture(ctx, panel.layer, panel.from, panel.to);
        let way = if place_taken { Vec2::ZERO } else { vec2(panel.rect.width(), 0.0) };
        let old = leaves(ctx, picture, panel.rect, way, place_taken);
        stage(ctx, |stage| stage.old_panels.push(old));
        ctx.request_repaint();
    }
    let Some(page) = page else {
        stage(ctx, |stage| stage.step = step);
        return;
    };
    let back = stage(ctx, |stage| step < stage.step);
    // The cover that travels back to its card is not left behind as well.
    let travels = stage(ctx, |stage| {
        let known = back && stage.hero.is_some() && stage.cards.iter().any(|(of, _)| *of == page.key);
        stage.hero_shapes.filter(|_| known)
    });
    let shapes = picture_without(ctx, page.layer, page.from, page.to, travels);
    let way = if back { -1.0 } else { 1.0 };
    let old = leaves(ctx, shapes, page.rect, vec2(-way * PAGE_WAY * 0.5, 0.0), true);
    stage(ctx, |stage| {
        stage.old_page = Some(old);
        (stage.way, stage.step) = (way, step);
        stage.flight = None;
        if back {
            let card = stage.cards.iter().position(|(of, _)| *of == page.key).map(|at| stage.cards.remove(at).1);
            if let (Some(card), Some(hero)) = (card, stage.hero.take()) {
                let from = Place { url: card.url, ..hero };
                stage.flight = Some(Flight { from, to: None, card: Some(card.rect) });
            }
        } else if let Some(card) = stage.touched.take() {
            stage.cards.retain(|(of, _)| *of != key);
            if stage.cards.len() >= CARDS_KEPT {
                stage.cards.remove(0);
            }
            stage.cards.push((key, card.clone()));
            stage.flight = Some(Flight { from: card, to: None, card: None });
        }
    });
    glide::begin(ctx, page_id(), glide::ENTER);
    if stage(ctx, |stage| stage.flight.is_some()) {
        glide::begin(ctx, flight_id(), glide::FLIGHT);
    }
}

/// A card's cover is drawn at `rect`, and the card was touched or not. Says whether the cover is still on its way there,
/// and then draws it by itself.
pub(super) fn card_cover(ctx: &Context, url: Option<&str>, rect: Rect, radius: f32, touched: bool) -> bool {
    let Some(url) = url else {
        return false;
    };
    stage(ctx, |stage| {
        if touched {
            stage.touched = Some(Place { url: url.to_string(), rect, radius });
        }
        let Some(flight) = &mut stage.flight else {
            return false;
        };
        let here = flight.card.is_some_and(|card| card.center().distance(rect.center()) < 8.0);
        if !here || flight.from.url != url {
            return false;
        }
        flight.to = Some(Place { url: url.to_string(), rect, radius });
        true
    })
}

/// The shapes painted since `from` are the page's own large cover and its shadow.
pub(super) fn hero_drawn(ui: &Ui, from: ShapeIdx) {
    let to = swipe::mark(ui);
    stage(ui.ctx(), |stage| stage.hero_shapes = Some((from, to)));
}

/// A page's own large cover is drawn at `rect`. Says how far a cover is that is still on its way there, and then draws
/// it by itself.
pub(super) fn hero_cover(ctx: &Context, url: Option<&str>, rect: Rect, radius: f32) -> Option<f32> {
    let place = Place { url: url.unwrap_or_default().to_string(), rect, radius };
    stage(ctx, |stage| {
        stage.hero = Some(place.clone());
        let Some(flight) = stage.flight.as_mut().filter(|flight| flight.card.is_none()) else {
            return false;
        };
        flight.to = Some(place);
        true
    })
    .then(|| glide::running(ctx, flight_id()).unwrap_or(1.0))
}

/// Paints the cover that travels, in `clip`. Call once page and panels are drawn.
pub(super) fn flight(app: &App, ui: &mut Ui, clip: Rect) {
    let ctx = &ui.ctx().clone();
    let Some(flight) = stage(ctx, |stage| stage.flight.clone()) else {
        return;
    };
    let at = glide::running(ctx, flight_id());
    // The page has no such place, or it is there.
    let (Some(at), Some(to)) = (at, &flight.to) else {
        glide::stop(ctx, flight_id());
        stage(ctx, |stage| stage.flight = None);
        ctx.request_repaint();
        return;
    };
    // It must be there anew in each frame.
    stage(ctx, |stage| _ = stage.flight.as_mut().map(|flight| flight.to = None));
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(clip));
    ui.set_clip_rect(clip);
    let larger = flight.from.rect.width().max(to.rect.width());
    super::widgets::paint_cover_with_thumbnail(
        ui,
        &app.palette,
        super::widgets::CoverSources {
            requested: Some(to.url.as_str()).filter(|url| !url.is_empty()),
            previous: Some(&flight.from.url),
            made_for: Some(Vec2::splat(if flight.card.is_some() { to.rect.width() } else { larger })),
            ..Default::default()
        },
        glide::between(flight.from.rect, to.rect, at),
        egui::lerp(flight.from.radius..=to.radius, at),
        crate::theme::Icon::Music,
        Some(app.backend.art()),
    );
}

/// Menus and small windows come up into their place, and they and dialogs fade when they are gone. Call when all of them are drawn.
pub(super) fn menus(ctx: &Context) {
    let layer = LayerId::new(Order::Foreground, Id::unique("stage-old-menus"));
    let (mut before, mut old) =
        stage(ctx, |stage| (std::mem::take(&mut stage.menus), std::mem::take(&mut stage.old_menus)));
    let mut open = Vec::new();
    if glide::lively(ctx) {
        let screen = ctx.viewport_rect();
        let layers = ctx.memory(|memory| memory.areas().visible_layer_ids());
        for menu in layers.into_iter().filter(|menu| menu.order == Order::Foreground) {
            let end = ctx.graphics(|graphics| graphics.get(menu).map(|list| list.next_idx()));
            let shapes = picture(ctx, menu, ShapeIdx(0), end.unwrap_or(ShapeIdx(0)));
            if shapes.shapes.is_empty() {
                continue;
            }
            // A dialog darkens the whole window and has its own way to come.
            let covers = |shape: &ClippedShape| shape.shape.visual_bounding_rect().contains_rect(screen.shrink(2.0));
            if shapes.shapes.iter().any(covers) {
                open.push((menu, shapes, 0.0));
                continue;
            }
            let id = Id::unique("stage-menu").with(menu.id);
            if !before.iter().any(|(seen, ..)| *seen == menu) {
                glide::begin(ctx, id, glide::SMALL);
            }
            if let Some(at) = glide::running(ctx, id) {
                let by = egui::emath::TSTransform::from_translation(vec2(0.0, MENU_WAY * (1.0 - at)));
                ctx.graphics_mut(|graphics| graphics.entry(menu).transform(by));
            }
            open.push((menu, shapes, MENU_WAY));
        }
        before.retain(|(menu, ..)| !open.iter().any(|(still, ..)| still == menu));
        for (_, shapes, way) in before {
            old.push(leaves(ctx, shapes, screen, vec2(0.0, way), true));
        }
        leave(ctx, layer, &mut old);
    }
    stage(ctx, |stage| (stage.menus, stage.old_menus) = (open, old));
}

/// What a finger presses.
#[derive(Clone, Copy)]
struct Pressed {
    id: Id,
    layer: LayerId,
    rect: Rect,
    clip: Rect,
}

/// Lights up what a finger presses as long as that is still a tap, and lets it fade afterwards. Call last.
pub(super) fn press(ctx: &Context) {
    let place = Id::unique("stage-pressed");
    let glow = Id::unique("stage-pressed-glow");
    if !glide::lively(ctx) {
        return;
    }
    let down = ctx.input(|input| input.pointer.any_down() && input.pointer.could_any_button_be_click());
    let hovered = if down { ctx.interaction_snapshot(|snapshot| Vec::from_iter(snapshot.hovered.iter().copied())) } else { vec![] };
    let screen = ctx.viewport_rect();
    let found = hovered.into_iter().find_map(|id| {
        let response = ctx.read_response(id)?;
        let small = response.rect.area() < screen.area() * 0.25;
        (small && response.sense.senses_click() && !response.sense.senses_drag() && response.enabled() && response.is_pointer_button_down_on()).then_some(
            Pressed { id, layer: response.layer_id, rect: response.rect, clip: response.interact_rect },
        )
    });
    let last = ctx.data(|data| data.get_temp::<Pressed>(place));
    if let Some(found) = found {
        if last.is_some_and(|last| last.id != found.id) {
            glide::stop(ctx, glow);
        }
        ctx.data_mut(|data| data.insert_temp(place, found));
    }
    let Some(pressed) = found.or(last) else {
        return;
    };
    let strength = glide::pressed(ctx, glow, found.is_some());
    if strength <= 0.0 {
        ctx.data_mut(|data| data.remove::<Pressed>(place));
        return;
    }
    let white = ctx.global_style().visuals.dark_mode;
    let alpha = (26.0 * strength) as u8;
    let color = if white { Color32::from_white_alpha(alpha) } else { Color32::from_black_alpha(alpha) };
    let round = pressed.rect.width().max(pressed.rect.height()) <= 66.0;
    let corner = if round { CornerRadius::same(33) } else { CornerRadius::same(6) };
    ctx.layer_painter(pressed.layer).with_clip_rect(pressed.clip).rect_filled(pressed.rect, corner, color);
}
