//! One song taking the place of another, in the bar and in the full player: the old one goes on the way the finger or
//! the button sent it and fades, and the new one comes after it. A change that nobody asked for is a plain cross-fade.

use egui::{Context, Id, Rect, Ui, Vec2, layers::ShapeIdx, vec2};

use super::stage::{self, Picture};
use crate::motion::glide;
use crate::touch::swipe;

/// How long a skip may take to change the song, in seconds, for the change to be its doing.
const ANSWER: f64 = 3.0;

/// What one place shows of a song.
#[derive(Clone)]
struct Shown {
    pass: u64,
    key: String,
    /// How it looked in the last frame, where it was.
    picture: Picture,
    /// The one that leaves, and which way.
    old: Option<(Picture, f32)>,
}

fn asked_id() -> Id {
    Id::unique("song-swap-asked")
}

/// A skip was asked for: to the next song everything goes to the left, to the one before to the right.
pub(super) fn asked(ctx: &Context, skip: swipe::Skip) {
    let way = if skip == swipe::Skip::Next { -1.0_f32 } else { 1.0 };
    let now = glide::now(ctx);
    ctx.data_mut(|data| data.insert_temp(asked_id(), (now, way)));
}

/// Call once `id` has drawn a song, already moved `by` a finger: from the first of `from` on the `cover`, and from the
/// second on the words of `song`. The cover may still be the last song's, and then changes later than the words. `way`
/// is how far what leaves goes, never out of `clip`.
#[allow(clippy::too_many_arguments, reason = "two parts of one thing, and where they are")]
pub(super) fn finish(
    ui: &Ui,
    id: Id,
    cover: &str,
    song: &str,
    from: [ShapeIdx; 2],
    clip: Rect,
    by: f32,
    way: f32,
) {
    if !glide::lively(ui.ctx()) {
        return;
    }
    let end = swipe::mark(ui);
    part(ui, id.with("cover"), cover, [from[0], from[1]], clip, by, way);
    part(ui, id.with("words"), song, [from[1], end], clip, by, way);
}

fn part(ui: &Ui, id: Id, key: &str, [from, to]: [ShapeIdx; 2], clip: Rect, by: f32, way: f32) {
    let ctx = ui.ctx();
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|data| data.get_temp::<Shown>(id)).filter(|last| last.pass + 1 >= pass);
    let mut old = last.as_ref().and_then(|last| last.old.clone());
    if let Some(last) = last.filter(|last| last.key != key) {
        let now = glide::now(ctx);
        let asked = ctx.data(|data| data.get_temp::<(f64, f32)>(asked_id()));
        let side = asked.filter(|(since, _)| now - since < ANSWER).map_or(0.0, |(_, side)| side);
        old = Some((last.picture, side));
        glide::begin(ctx, id, glide::SONG);
    }
    let layer = ui.layer_id();
    if let (Some(at), Some((picture, side))) = (glide::running(ctx, id), &old) {
        glide::faded(ui, from, to, at);
        swipe::moved_part(ui, clip, from, to, vec2(-side * way * (1.0 - at) - by, 0.0));
        stage::paint(ctx, layer, picture, clip, vec2(side * way * at, 0.0), 1.0 - at);
        keep(ctx, id, Shown { pass, key: key.to_string(), picture: stage::picture(ctx, layer, from, to), old });
    } else {
        keep(ctx, id, Shown { pass, key: key.to_string(), picture: stage::picture(ctx, layer, from, to), old: None });
    }
}

fn keep(ctx: &Context, id: Id, shown: Shown) {
    ctx.data_mut(|data| data.insert_temp(id, shown));
}

/// Lets what was drawn since `from` for the place `to` go there from where it was, when its place changes by itself.
/// A window of another size (`room`) has it there at once.
pub(super) fn settle(ui: &Ui, id: Id, from: ShapeIdx, to: Rect, room: Vec2, at_once: bool) {
    let ctx = ui.ctx();
    let ids = ["x", "y", "side"].map(|axis| id.with(axis));
    let last = ctx.data_mut(|data| std::mem::replace(data.get_temp_mut_or(id, room), room));
    if at_once || last != room || !glide::lively(ctx) {
        ids.iter().for_each(|id| glide::stop(ctx, *id));
    }
    let [x, y, side] = [(ids[0], to.left()), (ids[1], to.top()), (ids[2], to.width())]
        .map(|(id, to)| glide::toward(ctx, id, to, glide::ENTER));
    if (x, y, side) == (to.left(), to.top(), to.width()) {
        return;
    }
    glide::scaled(ui, from, to.min, side / to.width());
    swipe::moved(ui, ui.clip_rect(), from, vec2(x, y) - to.min.to_vec2());
}
