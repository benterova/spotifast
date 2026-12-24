//! What moves by itself: a value on its way from one place to another. It goes on from the speed something had under a
//! finger, can be sent elsewhere midway without a jump, and asks for frames only while it is on its way.
//!
//! Time decides, not the number of frames, but a frame that took long does not eat the motion: a step is never longer
//! than [`LONGEST_STEP`].

use egui::{
    Color32, Context, Id, IdMap, Pos2, Rect, Response, Shape, Ui, emath::TSTransform,
    epaint::shape_transform::adjust_colors, layers::ShapeIdx,
};

/// A press shows and goes, in seconds.
pub const PRESS: f32 = 0.09;
pub const RELEASE: f32 = 0.18;
/// Small things: an icon that changes, a menu, a picture that arrives.
pub const SMALL: f32 = 0.14;
/// A song that takes the place of another.
pub const SONG: f32 = 0.24;
/// Pages and panels coming and going.
pub const ENTER: f32 = 0.24;
pub const LEAVE: f32 = 0.16;
/// A cover on its way between a card and a page.
pub const FLIGHT: f32 = 0.28;

/// The longest step a frame makes, in seconds: two frames at 60 Hz and a bit.
const LONGEST_STEP: f64 = 0.036;
/// However fast something is thrown, it takes this long, in seconds.
const SHORTEST: f32 = 0.09;

/// A value on its way. It arrives without speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    from: f32,
    pub to: f32,
    /// At the start, in units a second.
    speed: f32,
    seconds: f32,
    age: f32,
    seen: f64,
}

impl Glide {
    /// Starts at once and slows down.
    pub fn new(from: f32, to: f32, seconds: f32, now: f64) -> Self {
        Self { from, to, speed: 3.0 * (to - from) / seconds.max(0.001), seconds, age: 0.0, seen: now }
    }

    /// Goes on from `speed`. What is fast gets there sooner and what rests is given a push, but nothing goes past `to`.
    pub fn thrown(from: f32, to: f32, speed: f32, seconds: f32, now: f64) -> Self {
        let way = to - from;
        let toward = speed * way.signum();
        let mut glide = Self::new(from, to, seconds, now);
        if way == 0.0 || seconds <= 0.0 {
            glide.speed = 0.0;
        } else if toward >= 0.0 {
            glide.seconds = (3.0 * way.abs() / toward.max(0.001)).clamp(SHORTEST.min(seconds), seconds);
            let most = 3.0 * way.abs() / glide.seconds;
            glide.speed = toward.clamp(most * 0.6, most) * way.signum();
        } else {
            // It turns round. It must not run far the wrong way.
            glide.speed = -toward.abs().min(2.0 * way.abs().max(0.01) / seconds) * way.signum();
        }
        glide
    }

    /// Sends it elsewhere from where it is, as fast as it goes now.
    pub fn turned(&self, to: f32, seconds: f32, now: f64) -> Self {
        Self::thrown(self.at(), to, self.speed(), seconds, now)
    }

    fn part(&self) -> f32 {
        if self.seconds <= 0.0 { 1.0 } else { (self.age / self.seconds).min(1.0) }
    }

    pub fn at(&self) -> f32 {
        let t = self.part();
        if t >= 1.0 {
            return self.to;
        }
        let start = (1.0 + 2.0 * t) * (1.0 - t).powi(2);
        start * self.from + (1.0 - start) * self.to + t * (1.0 - t).powi(2) * self.seconds * self.speed
    }

    pub fn speed(&self) -> f32 {
        let t = self.part();
        if t >= 1.0 {
            return 0.0;
        }
        6.0 * t * (1.0 - t) * (self.to - self.from) / self.seconds + (1.0 - t) * (1.0 - 3.0 * t) * self.speed
    }

    pub fn over(&self) -> bool {
        self.part() >= 1.0
    }

    /// How long it has not been looked at, in seconds.
    pub fn age(&self, now: f64) -> f64 {
        now - self.seen
    }

    /// Lets the time go on to `now`.
    pub fn step(&mut self, now: f64) -> f32 {
        self.age += passed(self.seen, now);
        self.seen = now;
        self.at()
    }
}

/// The seconds since a frame `seen` earlier that count for a motion.
pub(super) fn passed(seen: f64, now: f64) -> f32 {
    (now - seen).clamp(0.0, LONGEST_STEP) as f32
}

/// The time of this frame, as the glides count it.
pub fn now(ctx: &Context) -> f64 {
    ctx.input(|input| input.time)
}

/// Whether things move in this window: under a finger, unless less motion is asked for. A mouse has what it had.
pub fn lively(ctx: &Context) -> bool {
    crate::touch::active(ctx) && !super::reduced(ctx)
}

fn glides<R>(ctx: &Context, use_it: impl FnOnce(&mut IdMap<Glide>) -> R) -> R {
    ctx.data_mut(|data| use_it(data.get_temp_mut_or_default(Id::unique("glides"))))
}

/// Sends `id` on its way.
pub fn start(ctx: &Context, id: Id, glide: Glide) {
    glides(ctx, |glides| glides.insert(id, glide));
    ctx.request_repaint();
}

/// Starts from 0 to 1.
pub fn begin(ctx: &Context, id: Id, seconds: f32) {
    start(ctx, id, Glide::new(0.0, 1.0, super::seconds(ctx, seconds), now(ctx)));
}

pub fn stop(ctx: &Context, id: Id) {
    glides(ctx, |glides| glides.remove(&id));
}

/// Where `id` is, while it is on its way.
pub fn running(ctx: &Context, id: Id) -> Option<f32> {
    let now = now(ctx);
    let at = glides(ctx, |glides| {
        let glide = glides.get_mut(&id)?;
        let at = glide.step(now);
        if glide.over() {
            glides.remove(&id);
            return None;
        }
        Some(at)
    })?;
    ctx.request_repaint();
    Some(at)
}

/// Follows `to`, from where it is and as fast as it goes. The first time it is there at once.
pub fn toward(ctx: &Context, id: Id, to: f32, seconds: f32) -> f32 {
    let (now, seconds) = (now(ctx), super::seconds(ctx, seconds));
    let (at, over) = glides(ctx, |glides| {
        let glide = glides.entry(id).or_insert_with(|| Glide::new(to, to, 0.0, now));
        glide.step(now);
        if glide.to != to {
            *glide = glide.turned(to, seconds, now);
        }
        (glide.at(), glide.over())
    });
    if !over {
        ctx.request_repaint();
    }
    at
}

/// How far `id` is pressed, from 0 to 1. Nothing is kept of what is not touched.
pub fn pressed(ctx: &Context, id: Id, down: bool) -> f32 {
    let known = glides(ctx, |glides| {
        if down {
            glides.entry(id).or_insert_with(|| Glide::new(0.0, 0.0, 0.0, 0.0));
        }
        glides.contains_key(&id)
    });
    if !known {
        return 0.0;
    }
    let at = toward(ctx, id, if down { 1.0 } else { 0.0 }, if down { PRESS } else { RELEASE });
    if !down && at <= 0.0 {
        stop(ctx, id);
    }
    at
}

/// How far a finger presses what `response` belongs to, as long as that is still a tap.
pub fn press_of(ctx: &Context, response: &Response) -> f32 {
    if !lively(ctx) {
        return 0.0;
    }
    let tap = response.is_pointer_button_down_on() && ctx.input(|input| input.pointer.could_any_button_be_click());
    pressed(ctx, response.id.with("press"), tap)
}

/// How far `id` is on its way from its last `value` to this one, while it is. It must have been there in the last frame.
pub fn changed(ctx: &Context, id: Id, value: u64) -> Option<f32> {
    if !lively(ctx) {
        return None;
    }
    let (id, pass) = (id.with("changed"), ctx.cumulative_pass_nr());
    let last = ctx.data_mut(|data| data.get_temp_mut_or_default::<IdMap<(u64, u64)>>(Id::unique("glide-values")).insert(id, (value, pass)));
    if last.is_some_and(|(last, seen)| last != value && seen + 1 >= pass) {
        begin(ctx, id, SMALL);
    }
    running(ctx, id)
}

/// Makes a shape fainter. Words are not laid out again for it.
pub fn fade(shape: &mut Shape, opacity: f32) {
    match shape {
        Shape::Text(text) => text.opacity_factor *= opacity,
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|shape| fade(shape, opacity)),
        shape => adjust_colors(shape, move |color| {
            if *color != Color32::PLACEHOLDER {
                *color = color.gamma_multiply(opacity);
            }
        }),
    }
}

/// Makes what was painted in `ui`'s layer from `from` to before `to` fainter.
pub fn faded(ui: &Ui, from: ShapeIdx, to: ShapeIdx, opacity: f32) {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for index in from.0..to.0 {
            list.mutate_shape(ShapeIdx(index), |shape| fade(&mut shape.shape, opacity));
        }
    });
}

/// Draws what was painted in `ui`'s layer since `from` at `scale` around `center`. Pictures keep their texture.
pub fn scaled(ui: &Ui, from: ShapeIdx, center: Pos2, scale: f32) {
    if scale == 1.0 {
        return;
    }
    let turn = TSTransform::from_translation(center.to_vec2() * (1.0 - scale)) * TSTransform::from_scaling(scale);
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for index in from.0..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(index), |shape| shape.shape.transform(turn));
        }
    });
}

/// The place `part` of the way from one to the other.
pub fn between(from: Rect, to: Rect, part: f32) -> Rect {
    Rect::from_min_max(from.min.lerp(to.min, part), from.max.lerp(to.max, part))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut glide: Glide, step: f64, until: f64) -> f32 {
        let mut now = glide.seen;
        let end = now + until;
        while now < end - 1e-6 {
            now += step;
            glide.step(now);
        }
        glide.at()
    }

    #[test]
    fn it_is_the_same_at_60_and_90_hz() {
        for glide in [Glide::new(0.0, 1.0, 0.3, 5.0), Glide::thrown(0.2, 1.0, 3.0, 0.3, 5.0)] {
            let (a, b) = (run(glide, 1.0 / 60.0, 0.1), run(glide, 1.0 / 90.0, 0.1));
            assert!((a - b).abs() < 1e-3, "{a} {b}");
            assert_eq!(run(glide, 1.0 / 60.0, 0.4), 1.0);
            assert_eq!(run(glide, 1.0 / 90.0, 0.4), 1.0);
        }
    }

    #[test]
    fn a_long_frame_does_not_eat_the_motion() {
        let mut glide = Glide::new(0.0, 1.0, 0.3, 0.0);
        let at = glide.step(0.25);
        assert!(at < 0.4, "{at}");
        assert_eq!(glide.step(0.25), at, "no time, no step");
    }

    #[test]
    fn it_goes_one_way_and_never_past_the_end() {
        for speed in [0.0, 0.5, 4.0, 50.0] {
            let mut glide = Glide::thrown(0.3, 1.0, speed, 0.28, 0.0);
            let mut last = 0.3;
            for frame in 1..40 {
                let at = glide.step(f64::from(frame) / 90.0);
                assert!(at >= last - 1e-5 && at <= 1.0 + 1e-5, "{speed}: {last} {at}");
                last = at;
            }
            assert!(glide.over() && last == 1.0);
        }
    }

    #[test]
    fn a_fast_finger_gets_there_sooner() {
        let slow = Glide::thrown(0.5, 1.0, 0.0, 0.28, 0.0);
        let fast = Glide::thrown(0.5, 1.0, 10.0, 0.28, 0.0);
        assert_eq!(slow.seconds, 0.28);
        assert!(fast.seconds < 0.16 && fast.seconds >= SHORTEST);
        assert!((fast.speed() - 10.0).abs() < 0.01, "as fast as the finger");
    }

    #[test]
    fn turned_midway_it_neither_jumps_nor_stops_dead() {
        let mut glide = Glide::new(0.0, 1.0, 0.3, 0.0);
        glide.step(0.03);
        glide.step(0.06);
        let (at, speed) = (glide.at(), glide.speed());
        let mut back = glide.turned(0.0, 0.2, 0.06);
        assert_eq!(back.at(), at);
        assert!(back.speed() > 0.0 && back.speed() <= speed, "it slows down before it turns");
        for frame in 1..30 {
            let at = back.step(0.06 + f64::from(frame) / 60.0);
            assert!((-0.01..=1.0).contains(&at), "{at}");
        }
        assert_eq!(back.at(), 0.0);
    }

    /// Whether a frame at `time` asked for another one at once.
    fn frame(ctx: &Context, time: f64, show: impl FnMut(&mut Ui)) -> bool {
        let input = egui::RawInput { time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(input, show);
        output.textures_delta.clear();
        output.viewport_output.values().any(|view| view.repaint_delay.is_zero())
    }

    #[test]
    fn frames_are_asked_for_only_on_the_way() {
        let ctx = Context::default();
        let id = Id::unique("test");
        let mut to = 0.0;
        for step in 0..3 {
            frame(&ctx, f64::from(step) / 60.0, |ui| assert_eq!(toward(ui.ctx(), id, to, 0.2), 0.0));
        }
        assert!(!frame(&ctx, 0.05, |ui| _ = toward(ui.ctx(), id, to, 0.2)), "at rest");
        to = 1.0;
        assert!(frame(&ctx, 0.06, |ui| _ = toward(ui.ctx(), id, to, 0.2)));
        let mut last = 0.0;
        for step in 1..20 {
            frame(&ctx, 0.06 + f64::from(step) / 60.0, |ui| last = toward(ui.ctx(), id, to, 0.2));
        }
        assert_eq!(last, 1.0);
        assert!(!frame(&ctx, 0.5, |ui| _ = toward(ui.ctx(), id, to, 0.2)), "arrived");
    }

    #[test]
    fn a_press_leaves_nothing_behind() {
        let ctx = Context::default();
        let id = Id::unique("pressed");
        let count = |ctx: &Context| glides(ctx, |glides| glides.len());
        frame(&ctx, 0.0, |ui| assert_eq!(pressed(ui.ctx(), id, false), 0.0));
        assert_eq!(count(&ctx), 0);
        for step in 1..12 {
            frame(&ctx, f64::from(step) / 60.0, |ui| _ = pressed(ui.ctx(), id, true));
        }
        frame(&ctx, 0.2, |ui| assert_eq!(pressed(ui.ctx(), id, true), 1.0));
        for step in 1..20 {
            frame(&ctx, 0.2 + f64::from(step) / 60.0, |ui| _ = pressed(ui.ctx(), id, false));
        }
        assert_eq!(count(&ctx), 0);
        assert!(!frame(&ctx, 0.6, |ui| _ = pressed(ui.ctx(), id, false)));
    }

    #[test]
    fn less_motion_means_none() {
        let ctx = Context::default();
        crate::motion::apply(&ctx, true);
        let id = Id::unique("reduced");
        frame(&ctx, 0.0, |ui| _ = toward(ui.ctx(), id, 0.0, 0.2));
        frame(&ctx, 0.1, |ui| assert_eq!(toward(ui.ctx(), id, 1.0, 0.2), 1.0));
        frame(&ctx, 0.2, |ui| {
            begin(ui.ctx(), id, 0.2);
            assert_eq!(running(ui.ctx(), id), None);
        });
    }
}
