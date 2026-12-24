//! Rows of a list on their way to new places. What a list paints is laid out where it belongs, and only its shapes are
//! moved: when a row goes, the ones below close its gap, and a new one fades in where the others make room.
//!
//! A row is known by its key and by where it was, counted from the start of the list, so scrolling moves nothing in
//! here.

use egui::{Context, Id, Pos2, Ui, layers::ShapeIdx, vec2};

use super::glide;
use crate::touch::swipe;

/// How fast a row closes in on its place: nine tenths of the way take 0.14 s.
const STIFF: f32 = 16.0;
/// A row that comes from further away, in points, fades in where it is now. Nobody could follow it.
const FAR: f32 = 400.0;

/// Where a row belongs, how far from there it is still seen, and how much of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: f32,
    slip: f32,
    shown: f32,
}

/// The rows that a list drew last.
#[derive(Clone, Default)]
struct Places {
    rows: Vec<(u64, Place)>,
    /// How many there are, with those out of sight.
    count: usize,
    width: f32,
    pass: u64,
    seen: f64,
}

/// The rows a list draws in this frame.
pub struct Rows {
    id: Id,
    start: f32,
    width: f32,
    count: usize,
    /// Where each begins, and whose it is and where it belongs, or nothing for what never moves.
    drawn: Vec<(ShapeIdx, Option<(u64, f32)>)>,
}

impl Rows {
    /// A list of `count` rows whose content starts at `start`. Nothing without a finger.
    pub fn new(ui: &Ui, id: Id, start: Pos2, count: usize) -> Option<Self> {
        glide::lively(ui.ctx()).then(|| Self {
            id: id.with("rows"),
            start: start.y,
            width: ui.available_width(),
            count,
            drawn: Vec::new(),
        })
    }

    /// What is drawn from here on is the row `key`, which belongs at the height `top`.
    pub fn row(&mut self, ui: &Ui, key: u64, top: f32) {
        self.drawn.push((swipe::mark(ui), Some((key, top - self.start))));
    }

    /// The last row ends here.
    pub fn stop(&mut self, ui: &Ui) {
        self.drawn.push((swipe::mark(ui), None));
    }

    /// Moves what was drawn. Call once the list is.
    pub fn end(mut self, ui: &Ui) {
        self.stop(ui);
        let ctx = ui.ctx();
        let (now, pass) = (glide::now(ctx), ctx.cumulative_pass_nr());
        let last = ctx.data_mut(|data| data.remove_temp::<Places>(self.id));
        let last = last.filter(|last| last.pass + 1 >= pass && last.width == self.width);
        let dropped = ctx.data_mut(|data| data.remove_temp::<(u64, f32)>(dropped_id()));
        let known = last.is_some();
        let mut places = last.unwrap_or_default();
        if let Some((key, top)) = dropped
            && let Some((_, place)) = places.rows.iter_mut().find(|(of, _)| *of == key)
        {
            // It comes from under the finger, not from where it was taken.
            (place.at, place.slip) = (top - self.start, 0.0);
        }
        let named: Vec<_> = self.drawn.iter().filter_map(|(_, row)| *row).collect();
        let passed = glide::passed(places.seen, now);
        let other = known && places.count != self.count;
        let settled = settle(&places.rows, &named, passed, other);
        let clip = ui.clip_rect();
        let mut moving = false;
        let mut next = settled.iter();
        for pair in self.drawn.windows(2) {
            let [(from, Some(_)), (to, _)] = pair else {
                continue;
            };
            let Some((_, place)) = next.next() else {
                break;
            };
            if place.shown < 1.0 {
                glide::faded(ui, *from, *to, place.shown);
                moving = true;
            }
            if place.slip != 0.0 {
                swipe::moved_part(ui, clip, *from, *to, vec2(0.0, place.slip));
                moving = true;
            }
        }
        if moving {
            ctx.request_repaint();
        }
        let places = Places { rows: settled, count: self.count, width: self.width, pass, seen: now };
        ctx.data_mut(|data| data.insert_temp(self.id, places));
    }
}

fn dropped_id() -> Id {
    Id::unique("rows-dropped")
}

/// The row `key` was let go with its upper edge at the height `top`, and goes to its new place from there.
pub fn dropped(ctx: &Context, key: u64, top: f32) {
    ctx.data_mut(|data| data.insert_temp(dropped_id(), (key, top)));
}

/// The key of a song's row.
pub fn key(uri: &str) -> u64 {
    Id::unique(uri).value()
}

/// How each of `rows` is seen now, `passed` seconds after `last`. `other` says that there are more or fewer rows.
///
/// A row that was not seen before comes along with the one above it, for it was only out of sight. If that one stays
/// while others make room, the row is new and fades in.
fn settle(last: &[(u64, Place)], rows: &[(u64, f32)], passed: f32, other: bool) -> Vec<(u64, Place)> {
    let left = (-STIFF * passed).exp();
    let mut free: Vec<bool> = vec![true; last.len()];
    // The same song may be there twice: each goes with the copy nearest to it, and rather up than down.
    let was: Vec<_> = rows
        .iter()
        .map(|(key, at)| {
            let near = |index: &usize| (last[*index].1.at - at).abs() - if last[*index].1.at > *at { 0.5 } else { 0.0 };
            let same = (0..last.len()).filter(|index| free[*index] && last[*index].0 == *key);
            let index = same.min_by(|a, b| near(a).total_cmp(&near(b)))?;
            free[index] = false;
            Some(last[index].1)
        })
        .collect();
    let at_rest = |(key, at): &(u64, f32)| (*key, Place { at: *at, slip: 0.0, shown: 1.0 });
    // Another list altogether is simply there.
    if was.iter().flatten().count() * 2 < rows.len().min(last.len()) || last.is_empty() {
        return rows.iter().map(at_rest).collect();
    }
    let changed = other || rows.iter().zip(&was).any(|((_, at), was)| was.is_some_and(|was| was.at != *at));
    let mut above = 0.0;
    let mut settled = Vec::with_capacity(rows.len());
    for ((key, at), was) in rows.iter().zip(was) {
        let mut place = Place { at: *at, slip: 0.0, shown: 1.0 };
        match was {
            Some(was) => {
                place.slip = was.slip * left + (was.at - at);
                place.shown = (was.shown + passed / glide::SMALL).min(1.0);
                if place.slip.abs() < 0.5 {
                    place.slip = 0.0;
                } else if place.slip.abs() > FAR {
                    (place.slip, place.shown) = (0.0, 0.0);
                }
            }
            None if changed && above == 0.0 => place.shown = 0.0,
            None => place.slip = above,
        }
        above = place.slip;
        settled.push((*key, place));
    }
    settled
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIGH: f32 = 60.0;

    fn list(keys: &[u64]) -> Vec<(u64, f32)> {
        keys.iter().zip(0_u8..).map(|(key, index)| (*key, f32::from(index) * HIGH)).collect()
    }

    fn rest(keys: &[u64]) -> Vec<(u64, Place)> {
        settle(&[], &list(keys), 0.0, false)
    }

    fn slips(rows: &[(u64, Place)]) -> Vec<f32> {
        rows.iter().map(|(_, place)| place.slip).collect()
    }

    #[test]
    fn the_rows_below_close_the_gap_of_one_that_goes() {
        // The fifth was out of sight and comes along.
        let now = settle(&rest(&[1, 2, 3, 4]), &list(&[1, 3, 4, 5]), 0.0, true);
        assert_eq!(slips(&now), [0.0, HIGH, HIGH, HIGH]);
        assert!(now.iter().all(|(_, place)| place.shown == 1.0));
        let mut now = now;
        let mut last = HIGH;
        for _ in 0..40 {
            now = settle(&now, &list(&[1, 3, 4, 5]), 1.0 / 60.0, false);
            assert!(now[1].1.slip <= last && now[1].1.slip >= 0.0);
            last = now[1].1.slip;
        }
        assert_eq!(slips(&now), [0.0; 4]);
    }

    #[test]
    fn a_new_row_fades_in_where_the_others_make_room() {
        let now = settle(&rest(&[1, 2, 3]), &list(&[1, 9, 2, 3]), 0.0, true);
        assert_eq!(slips(&now), [0.0, 0.0, -HIGH, -HIGH]);
        assert_eq!(now[1].1.shown, 0.0);
        let later = settle(&now, &list(&[1, 9, 2, 3]), 0.5, false);
        assert_eq!(later[1].1.shown, 1.0);
        // The same at the end of the list.
        assert_eq!(settle(&rest(&[1, 2]), &list(&[1, 2, 9]), 0.0, true)[2].1.shown, 0.0);
    }

    #[test]
    fn a_moved_row_and_its_neighbours_change_places() {
        let now = settle(&rest(&[1, 2, 3]), &list(&[3, 1, 2]), 0.0, false);
        assert_eq!(slips(&now), [2.0 * HIGH, -HIGH, -HIGH]);
    }

    #[test]
    fn a_second_change_midway_goes_on_from_where_the_rows_are() {
        let first = settle(&rest(&[1, 2, 3, 4, 5]), &list(&[2, 3, 4, 5]), 0.0, true);
        let midway = settle(&first, &list(&[2, 3, 4, 5]), 0.05, false);
        let slip = midway[2].1.slip;
        assert!(slip > 0.0 && slip < HIGH);
        let again = settle(&midway, &list(&[3, 4, 5]), 0.0, true);
        assert!((again[1].1.slip - (HIGH + slip)).abs() < 0.01, "{slip} {again:?}");
    }

    #[test]
    fn a_song_that_is_there_twice_goes_up_when_the_first_leaves() {
        let now = settle(&rest(&[1, 2, 1, 3]), &list(&[2, 1, 3]), 0.0, true);
        assert_eq!(slips(&now), [HIGH, HIGH, HIGH]);
    }

    #[test]
    fn scrolling_and_another_list_move_nothing() {
        let scrolled: Vec<_> = list(&[1, 2, 3, 4, 5, 6]).split_off(2);
        let now = settle(&rest(&[1, 2, 3, 4]), &scrolled, 0.02, false);
        assert!(now.iter().all(|(_, place)| place.slip == 0.0 && place.shown == 1.0));
        let now = settle(&rest(&[1, 2, 3, 4]), &list(&[7, 8, 4, 9]), 0.02, false);
        assert!(now.iter().all(|(_, place)| place.slip == 0.0 && place.shown == 1.0));
    }

    #[test]
    fn it_is_the_same_at_60_and_90_hz() {
        let run = |frames: u8, step: f32| {
            let mut now = settle(&rest(&[1, 2, 3]), &list(&[2, 3]), 0.0, true);
            (0..frames).for_each(|_| now = settle(&now, &list(&[2, 3]), step, false));
            now[0].1.slip
        };
        assert!((run(6, 1.0 / 60.0) - run(9, 1.0 / 90.0)).abs() < 0.01);
    }
}
