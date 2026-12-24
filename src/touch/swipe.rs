//! What a swipe comes to: how far a song follows the finger and when it is far enough, when the bar or the cover
//! skips, and where the full player stands between closed and open. The drawing is with the views.

use egui::{Context, Id, Rect, Ui, Vec2, layers::ShapeIdx};

use super::axis::{Phase, Swipe};

/// How long something takes to spring back once it is let go, in seconds.
const SPRING_BACK: f32 = 0.22;
/// How much of the way is followed where there is nothing to do.
const STIFF: f32 = 0.12;
/// The least distance of a flick that counts, in points.
const FLICKED: f32 = 36.0;

/// What a swipe on a song does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Song {
    Queue,
    Like,
    Unqueue,
}

/// What there is to know about a song in a list to say what a swipe on it does.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    /// It is a song, and no episode.
    pub track: bool,
    /// It can be played, and the queue takes it.
    pub queueable: bool,
    /// Spotify can hold it in Liked Songs: no local file and nothing withdrawn.
    pub likeable: bool,
    pub liked: bool,
    /// It is a row of the queue.
    pub in_queue: bool,
    /// The queue can give this row up.
    pub removable: bool,
}

/// What a swipe to the right and one to the left do, as in Spotify's own app: to the right queues. To the left likes,
/// and never takes a like back; in the queue it removes instead.
pub fn song(facts: Facts) -> [Option<Song>; 2] {
    let right = facts.queueable.then_some(Song::Queue);
    let left = if facts.in_queue {
        facts.removable.then_some(Song::Unqueue)
    } else {
        (facts.track && facts.likeable && !facts.liked).then_some(Song::Like)
    };
    [right, left]
}

/// How far a song `width` wide goes before letting go does something.
pub fn far_enough(width: f32) -> f32 {
    (width * 0.2).clamp(64.0, 110.0)
}

/// Where a song is drawn for a finger that has gone `way` across, and what letting go does there.
pub fn follow(way: f32, width: f32, [right, left]: [Option<Song>; 2]) -> (f32, Option<Song>) {
    match if way > 0.0 { right } else { left } {
        Some(what) => (way.clamp(-width, width), (way.abs() >= far_enough(width)).then_some(what)),
        None => (way.clamp(-width, width) * STIFF, None),
    }
}

/// Where a skip goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Next,
    Previous,
}

/// What letting go now of the bar or the cover does: to the left goes on, to the right goes back.
pub fn skip(swipe: Swipe, width: f32) -> Option<Skip> {
    let way = swipe.way.x;
    let enough = if swipe.flick { FLICKED } else { (width * 0.25).clamp(48.0, 120.0) };
    (swipe.phase != Phase::Lost && way.abs() >= enough)
        .then_some(if way < 0.0 { Skip::Next } else { Skip::Previous })
}

/// How far open the full player stands under a finger, from 0 to 1, for a view `height` tall.
pub fn opened(swipe: Swipe, height: f32, open: bool) -> f32 {
    let part = swipe.way.y / height.max(1.0);
    (if open { 1.0 - part } else { -part }).clamp(0.0, 1.0)
}

/// Whether the full player is open once the finger is gone.
pub fn stays_open(swipe: Swipe, height: f32, open: bool) -> bool {
    let way = if open { swipe.way.y } else { -swipe.way.y };
    let enough = if swipe.flick { FLICKED } else { height * 0.25 };
    open != (swipe.phase == Phase::Lift && way >= enough)
}

/// Something on its way back to where it belongs.
#[derive(Clone, Copy)]
struct Spring {
    id: Id,
    from: f32,
    since: f64,
    song: Option<Song>,
}

fn springs<R>(ctx: &Context, use_it: impl FnOnce(&mut Vec<Spring>) -> R) -> R {
    ctx.data_mut(|data| use_it(data.get_temp_mut_or_default(Id::unique("touch-springs"))))
}

/// Let `id` go back from `from`. `song` is what a row's strip goes on showing meanwhile.
pub fn let_spring(ctx: &Context, id: Id, from: f32, song: Option<Song>) {
    let since = ctx.input(|input| input.time);
    springs(ctx, |springs| {
        // Those that went out of view never ended.
        springs.retain(|spring| spring.id != id && since - spring.since < 1.0);
        springs.push(Spring { id, from, since, song });
    });
    ctx.request_repaint();
}

/// Where `id` is on its way back.
pub fn springing(ctx: &Context, id: Id) -> Option<(f32, Option<Song>)> {
    let spring = springs(ctx, |springs| springs.iter().find(|spring| spring.id == id).copied())?;
    let took = (ctx.input(|input| input.time) - spring.since) as f32;
    let left = 1.0 - took / crate::motion::seconds(ctx, SPRING_BACK).max(0.001);
    if left <= 0.0 {
        springs(ctx, |springs| springs.retain(|spring| spring.id != id));
        return None;
    }
    ctx.request_repaint();
    Some((spring.from * left.powi(3), spring.song))
}

/// The next shape drawn in `ui`: where something to [`moved`] begins.
pub fn mark(ui: &Ui) -> ShapeIdx {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|graphics| graphics.entry(layer).next_idx())
}

/// Move everything drawn in `ui`'s layer since `from`, whole pixels at a time and never out of `clip`.
pub fn moved(ui: &Ui, clip: Rect, from: ShapeIdx, by: Vec2) {
    let scale = ui.ctx().pixels_per_point();
    let by = egui::emath::TSTransform::from_translation((by * scale).round() / scale);
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for index in from.0..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(index), |shape| {
                // The clip of a cell moves along with what it holds.
                shape.transform(by);
                shape.clip_rect = shape.clip_rect.intersect(clip);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    const SONG: Facts = Facts {
        track: true,
        queueable: true,
        likeable: true,
        liked: false,
        in_queue: false,
        removable: false,
    };

    #[test]
    fn a_song_is_queued_to_the_right_and_liked_to_the_left() {
        assert_eq!(song(SONG), [Some(Song::Queue), Some(Song::Like)]);
        assert_eq!(song(Facts { liked: true, ..SONG }), [Some(Song::Queue), None]);
        let queued = Facts { in_queue: true, removable: true, ..SONG };
        assert_eq!(song(queued), [Some(Song::Queue), Some(Song::Unqueue)]);
        // What the playlist goes on with cannot be taken out, and is not liked by mistake either.
        assert_eq!(song(Facts { removable: false, ..queued }), [Some(Song::Queue), None]);
    }

    #[test]
    fn nothing_happens_to_what_the_queue_and_the_likes_refuse() {
        // An episode can wait in the queue but is no song to like.
        assert_eq!(song(Facts { track: false, ..SONG }), [Some(Song::Queue), None]);
        // A local file that only this computer can play, one that nobody can, and a withdrawn song.
        assert_eq!(song(Facts { likeable: false, ..SONG }), [Some(Song::Queue), None]);
        assert_eq!(song(Facts { likeable: false, queueable: false, ..SONG }), [None, None]);
    }

    #[test]
    fn a_song_follows_the_finger_and_acts_from_one_point_on() {
        let both = [Some(Song::Queue), Some(Song::Like)];
        for width in [280.0, 520.0, 1200.0] {
            let enough = far_enough(width);
            assert!((64.0..=110.0).contains(&enough));
            assert_eq!(follow(enough - 1.0, width, both), (enough - 1.0, None));
            assert_eq!(follow(enough, width, both), (enough, Some(Song::Queue)));
            assert_eq!(follow(-enough, width, both), (-enough, Some(Song::Like)));
        }
        let (at, does) = follow(-200.0, 500.0, [Some(Song::Queue), None]);
        assert!((-30.0..-10.0).contains(&at) && does.is_none(), "it gives a little and does nothing");
    }

    fn swipe(way: Vec2, flick: bool, phase: Phase) -> Swipe {
        Swipe { way, flick, phase }
    }

    #[test]
    fn the_bar_skips_far_enough_or_with_a_flick() {
        let left = |way: f32, flick, phase| skip(swipe(vec2(-way, 5.0), flick, phase), 400.0);
        assert_eq!(left(99.0, false, Phase::Lift), None);
        assert_eq!(left(101.0, false, Phase::Lift), Some(Skip::Next));
        assert_eq!(left(40.0, true, Phase::Lift), Some(Skip::Next));
        assert_eq!(left(30.0, true, Phase::Lift), None);
        assert_eq!(left(300.0, true, Phase::Lost), None, "taken away by the system");
        assert_eq!(skip(swipe(vec2(150.0, 0.0), false, Phase::Lift), 400.0), Some(Skip::Previous));
    }

    #[test]
    fn the_player_opens_upwards_and_closes_downwards() {
        let up = swipe(vec2(0.0, -200.0), false, Phase::Lift);
        let down = swipe(vec2(0.0, 200.0), false, Phase::Lift);
        assert_eq!((opened(up, 800.0, false), opened(down, 800.0, true)), (0.25, 0.75));
        assert_eq!((opened(down, 800.0, false), opened(up, 800.0, true)), (0.0, 1.0));
        assert!(stays_open(up, 800.0, false) && !stays_open(down, 800.0, true));
        assert!(!stays_open(down, 800.0, false) && stays_open(up, 800.0, true));
        let short = swipe(vec2(0.0, -50.0), false, Phase::Lift);
        assert!(!stays_open(short, 800.0, false));
        assert!(stays_open(Swipe { flick: true, ..short }, 800.0, false));
        for lost in [up, down].map(|swipe| Swipe { phase: Phase::Lost, ..swipe }) {
            assert!(stays_open(lost, 800.0, true) && !stays_open(lost, 800.0, false));
        }
    }
}
