//! Whether the person uses a finger. A finger cannot hover and drags to scroll, so rows then leave the drag to the
//! list, buttons that wait for the pointer are always there, and one tap plays.
//!
//! The newest input decides, and a finger is assumed until a mouse moves: this build is for a tablet.

use egui::{Context, Event, InputOptions, Sense};

pub mod axis;
pub mod swipe;

/// How long a finger rests before the menu opens, in seconds.
const HOLD: f64 = 0.5;
/// How long a mouse that only moves does not count after a finger, in seconds.
const SETTLE: f64 = 1.5;

fn id() -> egui::Id {
    egui::Id::unique("last-input-was-touch")
}

/// Call once for each pass, before anything is drawn.
pub fn note(ctx: &Context) {
    let settling = settling(ctx);
    let mouse = ctx.input(|input| {
        let touch = input.events.iter().any(|event| matches!(event, Event::Touch { .. }));
        // egui repeats a touch as pointer events, so only those without a touch are a mouse.
        let pointer = input.events.iter().any(|event| {
            matches!(event, Event::PointerButton { .. } | Event::MouseWheel { .. })
                || !settling && matches!(event, Event::PointerMoved(_))
        });
        if touch { Some(false) } else { (pointer && !input.any_touches()).then_some(true) }
    });
    if let Some(mouse) = mouse {
        ctx.data_mut(|data| data.insert_temp(id(), !mouse));
    }
    // A finger that rests opens the menu as soon as it does elsewhere on a tablet. A slow mouse click stays a click.
    let click = if mouse == Some(false) { HOLD } else { InputOptions::default().max_click_duration };
    if mouse.is_some() && ctx.options(|options| options.input_options.max_click_duration != click) {
        ctx.options_mut(|options| options.input_options.max_click_duration = click);
    }
    axis::note(ctx);
}

/// Whether a finger was there a moment ago, or the window has just changed its size. The full player does both, and a
/// mouse that nobody touches is then reported at its new place in the window.
fn settling(ctx: &Context) -> bool {
    let (size, touched, now) = ctx.input(|input| {
        let touched = input.any_touches() || input.events.iter().any(|event| matches!(event, Event::Touch { .. }));
        (input.viewport_rect().size(), touched, input.time)
    });
    ctx.data_mut(|data| {
        let id = egui::Id::unique("window-size-and-since");
        let (last, since) = data.get_temp(id).unwrap_or((size, f64::NEG_INFINITY));
        let since = if last == size && !touched { since } else { now };
        data.insert_temp(id, (size, since));
        now - since < SETTLE
    })
}

/// Say that there is a touch screen before anybody touches it, once. egui lets a finger scroll only after it
/// has seen a touch, so the first swipe after the start moved nothing.
pub fn announce(ctx: &Context, input: &mut egui::RawInput) {
    let told = egui::Id::unique("touch-screen-announced");
    if ctx.data_mut(|data| std::mem::replace(data.get_temp_mut_or_default::<bool>(told), true)) {
        return;
    }
    input.events.push(Event::Touch {
        device_id: egui::TouchDeviceId(u64::MAX),
        id: egui::TouchId(u64::MAX),
        phase: egui::TouchPhase::Cancel,
        pos: egui::Pos2::ZERO,
        force: None,
    });
}

/// Keep what follows a press for the next frame, and call this before anything else looks at the input. egui looks for
/// what was pressed where the finger is at the end of the frame, and a quick swipe has left a small thing by then when a
/// frame takes long. What is carried by a drag also has to be let go before the finger is gone, or nobody knows where.
pub fn one_step(ctx: &Context, input: &mut egui::RawInput) {
    let id = egui::Id::unique("touch-events-for-the-next-frame");
    let mut events = ctx.data_mut(|data| data.remove_temp::<Vec<Event>>(id)).unwrap_or_default();
    events.append(&mut input.events);
    let press = events
        .iter()
        .position(|event| matches!(event, Event::PointerButton { pressed: true, .. }))
        .filter(|press| events[*press..].iter().any(|event| matches!(event, Event::PointerMoved(_))));
    let touched = events.iter().any(|event| matches!(event, Event::Touch { .. }));
    let drop = events
        .iter()
        .position(|event| matches!(event, Event::PointerButton { pressed: false, .. }))
        .filter(|_| egui::DragAndDrop::has_any_payload(ctx));
    let split = if touched { press.or(drop) } else { None };
    if let Some(last) = split
        && last + 1 < events.len()
    {
        let later = events.split_off(last + 1);
        ctx.data_mut(|data| data.insert_temp(id, later));
        ctx.request_repaint();
    }
    input.events = events;
}

fn cancelled_id() -> egui::Id {
    egui::Id::unique("touch-cancelled")
}

/// Let go of what a finger held when the system takes the finger away, for one of its own swipes for example. The
/// window system layer reports that as if the finger had lifted, which would click, drop or skip; a version of it that
/// only says that the pointer is gone would leave the button down. Either way it ends here where it was, too far moved
/// for a click, and [`cancelled`] says so. Call it last, once [`axis::steer`] has seen the input.
pub fn let_go(ctx: &Context, input: &mut egui::RawInput) {
    let (mut down, mut at) = ctx.input(|input| {
        let pointer = &input.pointer;
        (pointer.any_down(), pointer.latest_pos().or(pointer.press_origin()))
    });
    let (mut taken, mut cancelled) = (false, false);
    let mut events = Vec::with_capacity(input.events.len());
    for event in input.events.drain(..) {
        match &event {
            Event::Touch { phase: egui::TouchPhase::Cancel, id, .. } => taken = id.0 != u64::MAX,
            Event::PointerMoved(pos) => at = Some(*pos),
            Event::PointerButton { pos, pressed: false, .. } if down => {
                if taken {
                    events.extend(no_click(*pos));
                    cancelled = true;
                }
                (down, at) = (false, Some(*pos));
            }
            Event::PointerButton { pos, pressed, .. } => (down, at) = (*pressed, Some(*pos)),
            Event::PointerGone if down => {
                let pos = at.unwrap_or_default();
                events.extend(no_click(pos));
                events.push(Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                (down, cancelled) = (false, true);
            }
            _ => {}
        }
        events.push(event);
    }
    input.events = events;
    if cancelled {
        // What was carried is not dropped.
        egui::DragAndDrop::clear_payload(ctx);
    }
    ctx.data_mut(|data| data.insert_temp(cancelled_id(), cancelled));
}

/// Tells egui that this is no click, without moving anything: it counts how far each step is from the press.
fn no_click(at: egui::Pos2) -> [Event; 2] {
    [Event::PointerMoved(at + egui::vec2(0.0, 1000.0)), Event::PointerMoved(at)]
}

/// Whether the finger was taken away in this frame, so what it did must not count.
pub fn cancelled(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(cancelled_id())).unwrap_or(false)
}

/// Whether the last input came from a finger.
pub fn active(ctx: &Context) -> bool {
    // The tests written for a mouse start as a mouse; the ones for a finger say so.
    ctx.data(|data| data.get_temp(id())).unwrap_or(!cfg!(test))
}

/// What a row or a card senses. A mouse can drag it; under a finger the drag scrolls the list.
pub fn row_sense(ctx: &Context) -> Sense {
    if active(ctx) { Sense::click() } else { Sense::click_and_drag() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(ctx: &Context, events: Vec<Event>) {
        let input = egui::RawInput { events, ..Default::default() };
        let _ = ctx.run_ui(input, |ui| note(ui.ctx()));
    }

    #[test]
    fn the_first_swipe_can_scroll() {
        let ctx = Context::default();
        let mut input = egui::RawInput::default();
        announce(&ctx, &mut input);
        let _ = ctx.run_ui(input, |ui| note(ui.ctx()));
        assert!(ctx.input(|input| input.has_touch_screen() && !input.any_touches()));
        assert!(active(&ctx));
        let mut again = egui::RawInput::default();
        announce(&ctx, &mut again);
        assert!(again.events.is_empty(), "said once");
    }

    #[test]
    fn the_newest_input_decides() {
        let ctx = Context::default();
        ctx.data_mut(|data| data.insert_temp(id(), true));
        assert!(active(&ctx), "a finger until a mouse moves");
        assert!(!row_sense(&ctx).senses_drag());
        pass(&ctx, vec![Event::PointerMoved(egui::pos2(5.0, 5.0))]);
        assert!(!active(&ctx));
        assert!(row_sense(&ctx).senses_drag());
        let touch = |phase| Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(0),
            phase,
            pos: egui::pos2(9.0, 9.0),
            force: None,
        };
        // As the window system layer sends it: the touch and its pointer events together.
        pass(&ctx, vec![touch(egui::TouchPhase::Start), Event::PointerMoved(egui::pos2(9.0, 9.0))]);
        assert!(active(&ctx));
        pass(&ctx, vec![touch(egui::TouchPhase::End), Event::PointerGone]);
        assert!(active(&ctx), "lifting the finger changes nothing");
    }
}
