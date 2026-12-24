//! One finger gesture, one axis. A row that scrolls sideways inside a page that scrolls up and down used to take
//! every drag that started on it, whatever its direction, because egui gives a drag to the innermost scroll area at
//! the moment of the press.
//!
//! As on Android, nothing moves until the finger has gone [`SLOP`] points. Then the direction is judged once and
//! holds until the finger lifts: the row only for a clearly sideways movement ([`SIDEWAYS`]), else the page. Until
//! then egui is not told that the finger moves, so a small wobble is still a tap or a press and hold. The distance
//! held back is given out little by little as the finger goes on, so the content catches up without a jump.
//!
//! Things that can be swiped, such as a song or the bottom bar, say so with [`target`] and are treated the same: a
//! clearly sideways movement is theirs, any other is the page's, or theirs too where there is no page ([`Swipe`]).
//!
//! Only presses on such a row or thing are treated this way. The mouse, the wheel, the touchpad, and a finger anywhere
//! else are left alone.

use egui::scroll_area::{ScrollAreaOutput, State};
use egui::{Context, Event, Id, LayerId, Pos2, RawInput, Rect, ScrollArea, Ui, Vec2, Vec2b};

/// How far a finger goes before its direction is judged, in points. Android waits for 8.
pub const SLOP: f32 = 10.0;
/// The movement is sideways if it goes at least this many times as far across as up or down: within 30.5 degrees of
/// horizontal.
pub const SIDEWAYS: f32 = 1.7;
/// How much of the distance held back is given out for each point the finger goes on.
const CATCH_UP: f32 = 0.5;
/// A touch that stops something faster than this, in points a second, only stops it: it is no tap.
const GLIDING: f32 = 50.0;
/// A swipe that is over sooner than this, in seconds, is a flick, which needs less of a distance.
const FLICK: f64 = 0.3;
/// The speed of a finger is that of its last moments, in seconds.
const RECENT: f64 = 0.09;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Page,
}

/// Which way a finger goes that is `offset` away from where it came down. `None` while it is too early to say.
pub fn decide(offset: Vec2) -> Option<Axis> {
    if offset.length() < SLOP {
        None
    } else if offset.x.abs() >= SIDEWAYS * offset.y.abs() {
        Some(Axis::Row)
    } else {
        Some(Axis::Page)
    }
}

#[derive(Clone, Copy)]
struct Gesture {
    /// The scroll areas: the row under the finger and the page around it. The row can also be a thing to swipe, and
    /// then the page can be missing, which is [`Id::NULL`].
    row: Id,
    page: Id,
    /// Whether the row is a thing to swipe that also takes the movement up and down.
    sheet: bool,
    /// What egui believes is dragged until the direction is clear.
    dragged: Option<Id>,
    /// When the finger came down, and when it moved or lifted last.
    since: f64,
    now: f64,
    /// Where the finger came down, and where it is.
    origin: Pos2,
    finger: Pos2,
    /// Where egui believes the finger is.
    told: Pos2,
    axis: Option<Axis>,
    /// Where the finger was in the last few frames, the newest last.
    trail: [(f64, Pos2); 6],
    /// The way still held back: a direction and a distance.
    behind: Vec2,
    left: f32,
    /// The touch stopped a glide, so it must not open anything.
    stopped_glide: bool,
    /// The finger lifted, or a press and hold took it. The areas are held still for this one pass more.
    over: bool,
}

impl Gesture {
    /// The scroll area that moves.
    fn moving(&self) -> Option<Id> {
        self.axis.map(|axis| {
            if axis == Axis::Row {
                self.row
            } else {
                self.page
            }
        })
    }

    /// Notes where the finger is in this frame.
    fn track(&mut self) {
        let last = self.trail.len() - 1;
        if self.trail[last].0 < self.now {
            self.trail.rotate_left(1);
        }
        self.trail[last] = (self.now, self.finger);
    }

    /// How fast the finger goes, in points a second. One that has come to rest has no speed.
    fn speed(&self) -> Vec2 {
        let (end, to) = self.trail[self.trail.len() - 1];
        let start = self.trail.iter().find(|(time, _)| end - time <= RECENT || *time == self.trail[self.trail.len() - 2].0);
        match start {
            Some((time, from)) if end > *time && self.now - end <= RECENT => (to - *from) / (end - time) as f32,
            _ => Vec2::ZERO,
        }
    }

    /// The finger moved. Returns where egui should believe it is, or nothing while undecided.
    fn moved(&mut self, to: Pos2) -> Option<Pos2> {
        if self.axis.is_none() {
            self.finger = to;
            self.axis = Some(decide(to - self.origin)?);
            let ahead = to - self.told;
            self.left = ahead.length().min(SLOP);
            self.behind = ahead.normalized();
        } else {
            self.left = (self.left - CATCH_UP * (to - self.finger).length()).max(0.0);
            self.finger = to;
        }
        self.told = to - self.behind * self.left;
        Some(self.told)
    }
}

/// A thing that can be swiped, as drawn in this pass.
#[derive(Clone, Copy)]
struct Target {
    id: Id,
    rect: Rect,
    layer: LayerId,
    page: Option<Id>,
    sheet: bool,
}

/// How far a finger has gone on a [`target`], once its direction is clear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swipe {
    pub way: Vec2,
    /// How fast the finger goes, or went when it lifted, in points a second.
    pub speed: Vec2,
    /// Whether it was short in time. Counts once it is over.
    pub flick: bool,
    pub phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The finger is down.
    Follow,
    /// It lifted in this frame.
    Lift,
    /// The system took it away in this frame, so it does nothing.
    Lost,
}

/// Say that `rect` can be swiped sideways, for one pass. A `sheet` also takes the movement up and down ([`sheet`]);
/// anything else leaves that to the page around it. What is said last lies on top.
pub fn target(ui: &Ui, id: Id, rect: Rect, sheet: bool) {
    let rect = rect.intersect(ui.clip_rect());
    if !ui.is_enabled() || !rect.is_positive() {
        return;
    }
    tracker(ui.ctx(), |tracker| {
        let page = tracker.pages.last().copied();
        let layer = ui.layer_id();
        tracker.targets.push(Target { id, rect, layer, page, sheet });
    });
}

fn swiped(ctx: &Context, is_it: impl Fn(&Gesture) -> bool) -> Option<Swipe> {
    let gesture = tracker(ctx, |tracker| tracker.gesture).filter(|gesture| is_it(gesture))?;
    Some(Swipe {
        way: gesture.told - gesture.origin,
        speed: gesture.speed(),
        flick: gesture.now - gesture.since < FLICK,
        phase: match (gesture.over, super::cancelled(ctx)) {
            (false, _) => Phase::Follow,
            (true, false) => Phase::Lift,
            (true, true) => Phase::Lost,
        },
    })
}

/// The sideways swipe on the target `id`, if there is one.
pub fn sideways(ctx: &Context, id: Id) -> Option<Swipe> {
    swiped(ctx, |gesture| gesture.row == id && gesture.axis == Some(Axis::Row))
}

/// The movement up or down that began on a sheet, if there is one.
pub fn sheet(ctx: &Context) -> Option<Swipe> {
    swiped(ctx, |gesture| gesture.sheet && gesture.axis == Some(Axis::Page))
}

#[derive(Clone, Default)]
struct Tracker {
    targets: Vec<Target>,
    /// Rows with more to show than fits, each with the page around it, as drawn in this pass.
    rows: Vec<(Id, Id)>,
    /// The pages being drawn, outermost first.
    pages: Vec<Id>,
    gesture: Option<Gesture>,
}

fn tracker<R>(ctx: &Context, use_it: impl FnOnce(&mut Tracker) -> R) -> R {
    ctx.data_mut(|data| use_it(data.get_temp_mut_or_default(Id::unique("touch-axis"))))
}

/// The widget with which egui lets a finger drag the scroll area `area`.
fn handle(area: Id) -> Id {
    area.with("area")
}

/// Call once for each pass, before anything is drawn: notices when egui gives a finger to a row.
pub(super) fn note(ctx: &Context) {
    let (press, touch, pressed, now) = ctx.input(|input| {
        let pointer = &input.pointer;
        let press = pointer
            .any_down()
            .then(|| pointer.press_origin().zip(pointer.latest_pos()))
            .flatten();
        (press, input.any_touches(), pointer.any_pressed(), input.time)
    });
    let held_still = ctx.interaction_snapshot(|snapshot| snapshot.long_touched.is_some());
    let on_top = press.and_then(|(origin, _)| ctx.layer_id_at(origin));
    let menu = pressed && egui::Popup::is_any_open(ctx);
    let started = ctx.drag_started_id();
    let dragged = ctx.dragged_id();
    let new = tracker(ctx, |tracker| {
        let rows = std::mem::take(&mut tracker.rows);
        let targets = std::mem::take(&mut tracker.targets);
        tracker.pages.clear();
        tracker.gesture = tracker.gesture.filter(|gesture| !gesture.over);
        if let Some(gesture) = &mut tracker.gesture {
            let taken = gesture.axis.is_none() && (dragged != gesture.dragged || held_still);
            gesture.over = press.is_none() || taken;
        }
        let (origin, told) = press.filter(|_| touch)?;
        if tracker.gesture.is_some() {
            return None;
        }
        let row = started.and_then(|started| rows.into_iter().find(|(row, _)| handle(*row) == started));
        let (row, page, sheet) = match row {
            Some((row, page)) => (row, page, false),
            None if pressed && !menu => {
                let target = targets
                    .iter()
                    .rev()
                    .find(|target| target.rect.contains(origin) && Some(target.layer) == on_top)?;
                // Something in it that is dragged itself, such as a slider, keeps the finger, but not the target itself.
                if started.is_some_and(|started| started != target.id) && started != target.page.map(handle) {
                    return None;
                }
                let page = target.page.filter(|page| started == Some(handle(*page)));
                (target.id, page.unwrap_or(Id::NULL), target.sheet)
            }
            None => return None,
        };
        Some(Gesture {
            row,
            page,
            sheet,
            dragged,
            since: now,
            now,
            origin,
            finger: told,
            told,
            axis: None,
            trail: [(now, origin); 6],
            behind: Vec2::ZERO,
            left: 0.0,
            stopped_glide: false,
            over: false,
        })
    });
    if let Some(mut gesture) = new {
        gesture.stopped_glide = [gesture.row, gesture.page].iter().any(|area| {
            State::load(ctx, *area).is_some_and(|state| state.velocity().length() > GLIDING)
        });
        tracker(ctx, |tracker| tracker.gesture = Some(gesture));
    }
}

/// Call before each frame with the input egui is about to get: holds a finger on a row back until its direction is
/// clear and hands the drag to the page if it goes up or down.
pub fn steer(ctx: &Context, input: &mut RawInput) {
    let Some(mut gesture) = tracker(ctx, |tracker| tracker.gesture).filter(|gesture| !gesture.over)
    else {
        return;
    };
    if let Some(time) = input.time {
        gesture.now = time;
    }
    let mut lifted = false;
    let mut moved = false;
    let mut cancelled = false;
    let mut events = Vec::with_capacity(input.events.len() + 3);
    // Tells egui that this is no click, without moving anything: it counts how far each step is from the press.
    let no_click = |events: &mut Vec<Event>, gesture: &Gesture| {
        events.extend(super::no_click(gesture.told));
    };
    if std::mem::take(&mut gesture.stopped_glide) {
        no_click(&mut events, &gesture);
    }
    for mut event in input.events.drain(..) {
        match &mut event {
            Event::Touch {
                phase: egui::TouchPhase::Cancel,
                ..
            } => cancelled = true,
            Event::PointerMoved(pos) if !lifted => {
                moved = true;
                let undecided = gesture.axis.is_none();
                let Some(told) = gesture.moved(*pos) else {
                    continue;
                };
                if undecided {
                    no_click(&mut events, &gesture);
                    let moving = gesture.moving().filter(|moving| *moving != Id::NULL);
                    if let Some(moving) = moving
                        && ctx.dragged_id() != Some(handle(moving))
                    {
                        ctx.set_dragged_id(handle(moving));
                    }
                }
                *pos = told;
            }
            Event::PointerButton {
                pos,
                pressed: false,
                ..
            } if !lifted => {
                if cancelled {
                    no_click(&mut events, &gesture);
                }
                *pos = gesture.told;
                lifted = true;
            }
            _ => {}
        }
        events.push(event);
    }
    if moved {
        gesture.track();
    }
    input.events = events;
    tracker(ctx, |tracker| tracker.gesture = Some(gesture));
}

/// Whether the scroll area `id` must stand still because the finger is on a row and does not move this one.
fn held(ctx: &Context, id: Id) -> bool {
    let still = tracker(ctx, |tracker| {
        tracker.gesture.is_some_and(|gesture| {
            (id == gesture.row || id == gesture.page) && gesture.moving() != Some(id)
        })
    });
    still
        // One that springs back from beyond its edge gets there by itself.
        && State::load(ctx, id).is_some_and(|state| state.velocity() != Vec2::ZERO && state.overscroll() == Vec2::ZERO)
}

/// Show `area`, whose id is `id` and which scrolls along `axes`, as part of the gestures above.
pub fn show<R>(
    ui: &mut Ui,
    id: Id,
    axes: Vec2b,
    area: ScrollArea,
    contents: impl FnOnce(&mut Ui) -> R,
) -> ScrollAreaOutput<R> {
    // egui keeps the speed of a scroll area to itself, but ends a glide with less than this left to go.
    let normal = held(ui.ctx(), id).then(|| {
        let kinetic = &mut ui.spacing_mut().scroll.kinetic;
        let normal = *kinetic;
        kinetic.stop_distance = f32::INFINITY;
        normal
    });
    if axes.y {
        tracker(ui.ctx(), |tracker| tracker.pages.push(id));
    }
    let output = area.show(ui, |ui| {
        if let Some(normal) = normal {
            ui.spacing_mut().scroll.kinetic = normal;
        }
        contents(ui)
    });
    if let Some(normal) = normal {
        ui.spacing_mut().scroll.kinetic = normal;
    }
    if axes.y {
        tracker(ui.ctx(), |tracker| tracker.pages.pop());
    } else if axes.x && output.content_size.x > output.inner_rect.width() {
        tracker(ui.ctx(), |tracker| {
            if let Some(page) = tracker.pages.last() {
                tracker.rows.push((id, *page));
            }
        });
    }
    output
}

#[cfg(test)]
#[path = "axis_tests.rs"]
mod tests;
