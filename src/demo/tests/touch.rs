//! The finger's gestures on the whole app with sample data, fed the way the window does.

use super::*;
use egui::{Event, Pos2, Rect, TouchPhase, Vec2, pos2, vec2};

struct Finger {
    ctx: egui::Context,
    app: App,
    size: Vec2,
    time: f64,
    tree: Option<egui::accesskit::TreeUpdate>,
    repaint: std::time::Duration,
    /// The words painted last: what, where, how strong, and where they are cut off.
    words: Vec<(String, Pos2, f32, Rect)>,
}

const SCREENS: [Vec2; 3] = [vec2(1280.0, 800.0), vec2(800.0, 1280.0), vec2(640.0, 800.0)];

impl Finger {
    fn new(name: &str, size: Vec2, page: &str, show: Option<&str>) -> Self {
        let (ctx, mut app) = accessible_app(name);
        app.backend.set_offline(true);
        apply_flags(&mut app, Some(page), show);
        let mut finger = Self { ctx, app, size, time: 0.0, tree: None, repaint: Default::default(), words: vec![] };
        // The first touch says that this is a tablet.
        finger.tap(pos2(2.0, 2.0));
        finger.rest(8);
        finger
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        crate::touch::announce(&self.ctx, &mut input);
        crate::touch::one_step(&self.ctx, &mut input);
        crate::touch::axis::steer(&self.ctx, &mut input);
        crate::touch::let_go(&self.ctx, &mut input);
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            crate::touch::note(ui.ctx());
            app.frame_ui(ui);
        });
        output.textures_delta.clear();
        self.words.clear();
        for clipped in &output.shapes {
            if let egui::Shape::Text(text) = &clipped.shape {
                // What fades out has a factor of its own, and what fades in has fainter letters.
                let letters = text.galley.rows.iter().flat_map(|row| &row.visuals.mesh.vertices);
                let alpha = letters.map(|vertex| vertex.color.a()).max().unwrap_or(0);
                let strength = text.opacity_factor * alpha as f32 / 255.0;
                self.words.push((text.galley.job.text.clone(), text.pos, strength, clipped.clip_rect));
            }
        }
        self.tree = output.platform_output.accesskit_update.or(self.tree.take());
        self.repaint = output.viewport_output.values().map(|view| view.repaint_delay).min().unwrap();
    }

    fn rest(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(vec![]);
        }
    }

    /// Nothing asks for frames any more. Covers that a network brings meanwhile fade in, so it may take more than one look.
    fn comes_to_rest(&mut self, what: &str) {
        for _ in 0..40 {
            self.rest(60);
            if self.repaint > std::time::Duration::from_millis(100) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("{what}: {:?} {:?}", self.repaint, self.ctx.repaint_causes());
    }

    fn events(phase: TouchPhase, pos: Pos2) -> Vec<Event> {
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut events = vec![Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(1),
            phase,
            pos,
            force: None,
        }];
        match phase {
            TouchPhase::Start => events.extend([Event::PointerMoved(pos), button(true)]),
            TouchPhase::Move => events.push(Event::PointerMoved(pos)),
            TouchPhase::End | TouchPhase::Cancel => events.extend([button(false), Event::PointerGone]),
        }
        events
    }

    fn tap(&mut self, at: Pos2) {
        self.frame(Self::events(TouchPhase::Start, at));
        self.frame(Self::events(TouchPhase::End, at));
    }

    /// Half a second, so that no flick.
    fn pull(&mut self, from: Pos2, way: Vec2) {
        self.frame(Self::events(TouchPhase::Start, from));
        for step in 1..=30 {
            self.frame(Self::events(TouchPhase::Move, from + way * (step as f32 / 30.0)));
        }
    }

    fn swipe(&mut self, from: Pos2, way: Vec2) {
        self.pull(from, way);
        self.frame(Self::events(TouchPhase::End, from + way));
        self.rest(30);
    }

    fn song(&mut self, name: &str) -> Rect {
        self.rest(2);
        let named = format!("Play {name},");
        let tree = self.tree.as_ref().unwrap();
        let bounds = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.label().is_some_and(|label| label.starts_with(&named)))
            .find_map(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("no row {name}"));
        Rect::from_min_max(
            pos2(bounds.x0 as f32, bounds.y0 as f32),
            pos2(bounds.x1 as f32, bounds.y1 as f32),
        )
    }

    /// The middle of the cover in the full player.
    fn cover(&self) -> Pos2 {
        let rect = self.ctx.data(|data| data.get_temp::<Rect>(egui::Id::unique("player-cover-swipe")));
        rect.expect("a cover").center()
    }

    /// How far open the full player stands: its cover's way from the bar tells.
    fn place(&self) -> f32 {
        crate::ui::sheet_place(&self.ctx)
    }

    /// Where and how strong `words` are painted within `place`, each time that they are.
    fn painted(&self, words: &str, place: Rect) -> Vec<(Pos2, f32)> {
        self.words
            .iter()
            .filter(|(of, at, _, clip)| of == words && place.contains(*at) && clip.is_positive())
            .map(|(_, at, opacity, _)| (*at, *opacity))
            .collect()
    }

    fn toasts(&self) -> Vec<&str> {
        self.app.toasts.iter().map(|toast| toast.message.as_str()).collect()
    }
}

/// A song of the playlist on show that is not liked, by name and address.
fn unliked(app: &App) -> (String, String) {
    let items = &app.playlist_pages["pl1"].items.items;
    items
        .iter()
        .take(5)
        .filter_map(|row| row.playable())
        .find(|item| item.is_track() && app.is_saved(item.uri()) != Some(true))
        .map(|item| (item.name().to_string(), item.uri().to_string()))
        .expect("a song that is not liked")
}

#[test]
fn a_song_is_queued_to_the_right_and_liked_to_the_left() {
    for (index, size) in SCREENS.into_iter().enumerate() {
        let mut finger = Finger::new(&format!("touch-song-{index}"), size, "playlist:pl1", None);
        let (name, uri) = unliked(&finger.app);
        let at = finger.song(&name).center();
        let playing = finger.app.now_playing().unwrap().uri;
        // Not far enough, and back to where it was.
        finger.swipe(at, vec2(50.0, 3.0));
        finger.swipe(at, vec2(-50.0, 3.0));
        assert_eq!(finger.toasts(), Vec::<&str>::new(), "{size}");
        // Taken away by the system.
        finger.pull(at, vec2(150.0, 5.0));
        finger.frame(Finger::events(TouchPhase::Cancel, at + vec2(150.0, 5.0)));
        finger.rest(30);
        assert_eq!(finger.toasts(), Vec::<&str>::new(), "{size}");
        // Up and down is the page's.
        finger.swipe(at, vec2(90.0, -90.0));
        assert_eq!(finger.toasts(), Vec::<&str>::new(), "{size}");
        finger.swipe(at, vec2(90.0, 120.0));
        finger.rest(90);
        let at = finger.song(&name).center();
        finger.swipe(at, vec2(150.0, 5.0));
        assert_eq!(finger.toasts(), [format!("{name} added to queue")], "{size}");
        finger.app.toasts.clear();
        assert_ne!(finger.app.is_saved(&uri), Some(true));
        finger.swipe(at, vec2(-150.0, 5.0));
        assert_eq!(finger.toasts(), ["Added to Liked Songs"], "{size}");
        assert_eq!(finger.app.is_saved(&uri), Some(true), "{size}");
        // Once more does not take the like back.
        finger.swipe(at, vec2(-150.0, 5.0));
        assert_eq!(finger.app.is_saved(&uri), Some(true), "{size}");
        assert_eq!(finger.app.now_playing().unwrap().uri, playing, "no swipe was a tap");
        finger.app.backend.shutdown();
    }
}

#[test]
fn a_whole_swipe_in_one_slow_frame_still_counts() {
    let mut finger = Finger::new("touch-slow", SCREENS[0], "playlist:pl1", None);
    let (name, _) = unliked(&finger.app);
    let at = finger.song(&name).center();
    let mut events = Finger::events(TouchPhase::Start, at);
    for step in 1..=8 {
        events.extend(Finger::events(TouchPhase::Move, at + vec2(20.0 * step as f32, 0.0)));
    }
    events.extend(Finger::events(TouchPhase::End, at + vec2(160.0, 0.0)));
    finger.frame(events);
    finger.rest(30);
    assert_eq!(finger.toasts(), [format!("{name} added to queue")]);
    finger.app.backend.shutdown();
}

#[test]
fn what_cannot_be_played_is_neither_queued_nor_liked() {
    let mut finger = Finger::new("touch-unplayable", SCREENS[0], "playlist:pl1", None);
    let (name, uri) = unliked(&finger.app);
    let page = finger.app.playlist_pages.get_mut("pl1").unwrap();
    for row in &mut page.items.items {
        if let Some(PlayableItem::Track(track)) = &mut row.item
            && track.uri == uri
        {
            track.is_playable = Some(false);
        }
    }
    finger.app.playlist_pages.get_mut("pl1").unwrap().items.revision += 1;
    let at = finger.song(&name).center();
    finger.swipe(at, vec2(150.0, 0.0));
    finger.swipe(at, vec2(-150.0, 0.0));
    assert_eq!(finger.toasts(), Vec::<&str>::new());
    assert_ne!(finger.app.is_saved(&uri), Some(true));
    finger.app.backend.shutdown();
}

#[test]
fn a_queued_song_is_moved_by_its_handle_and_taken_out_with_a_swipe() {
    for (index, size) in SCREENS.into_iter().enumerate() {
        let mut finger = Finger::new(&format!("touch-queue-{index}"), size, "playlist:pl1", Some("queue"));
        let uris = seed_queued_songs(&mut finger.app);
        let first = finger.song("Queued 0");
        let last = finger.song("Queued 2");
        // The handle is where the length was.
        let handle = pos2(first.right() - 30.0, first.center().y);
        finger.swipe(handle, vec2(0.0, last.bottom() - 2.0 - handle.y));
        let moved = [&uris[1], &uris[2], &uris[0]].map(Clone::clone);
        assert_eq!(finger.app.manual_queue, moved, "{size}");
        let row = finger.song("Queued 2").center();
        // The system takes the finger away: it stays.
        finger.pull(row, vec2(-120.0, 0.0));
        finger.frame(Finger::events(TouchPhase::Cancel, row - vec2(120.0, 0.0)));
        finger.rest(20);
        assert_eq!(finger.app.manual_queue, moved, "{size}");
        finger.swipe(row, vec2(-120.0, 0.0));
        assert_eq!(finger.app.manual_queue, [uris[1].clone(), uris[0].clone()], "{size}");
        finger.app.backend.shutdown();
    }
}

#[test]
fn the_bar_skips_sideways_and_opens_the_player_upwards() {
    for (index, size) in SCREENS.into_iter().enumerate() {
        let mut finger = Finger::new(&format!("touch-bar-{index}"), size, "playlist:pl1", None);
        let waiting = |app: &App| app.queue.get().unwrap().queue.len();
        let before = waiting(&finger.app);
        // On the title, clear of the seek bar.
        let title = pos2(140.0, size.y - 46.0);
        let page = finger.app.page().clone();
        finger.swipe(title, vec2(-30.0, 0.0));
        assert_eq!(waiting(&finger.app), before, "{size}");
        finger.swipe(title, vec2(-160.0, 4.0) * if size.x < 700.0 { 0.85 } else { 1.0 });
        assert_eq!(waiting(&finger.app), before - 1, "{size}");
        assert_eq!(finger.app.page(), &page, "no title was tapped");

        assert!(!finger.app.show_lyrics_panel);
        finger.swipe(title, vec2(0.0, -100.0));
        assert!(finger.app.lyrics_fullscreen.is_none(), "{size}: too short and slow");
        finger.swipe(title, vec2(10.0, -400.0));
        assert!(finger.app.lyrics_fullscreen.is_some(), "{size}");
        // The cover skips too, and a pull down closes.
        let cover = finger.cover();
        let before = waiting(&finger.app);
        finger.swipe(cover, vec2(-125.0, 0.0));
        assert_eq!(waiting(&finger.app), before - 1, "{size}");
        finger.swipe(cover, vec2(0.0, 60.0));
        assert!(finger.app.lyrics_fullscreen.is_some(), "{size}: too short and slow");
        finger.swipe(cover, vec2(0.0, 300.0));
        assert!(finger.app.lyrics_fullscreen.is_none(), "{size}");
        assert!(!finger.app.show_lyrics_panel, "{size}: the page is as it was");
        finger.app.backend.shutdown();
    }
}

#[test]
fn the_player_follows_the_finger_and_goes_on_without_a_jump() {
    for (index, size) in SCREENS.into_iter().enumerate() {
        let mut finger = Finger::new(&format!("touch-sheet-{index}"), size, "playlist:pl1", None);
        let title = pos2(140.0, size.y - 46.0);
        finger.pull(title, vec2(0.0, -300.0));
        let held = finger.place();
        assert!((0.25..0.6).contains(&held), "{size}: {held}");
        finger.frame(Finger::events(TouchPhase::End, title - vec2(0.0, 300.0)));
        let mut last = finger.place();
        assert!((last - held).abs() < 0.02, "{size}: {held} {last}");
        for _ in 0..4 {
            finger.frame(vec![]);
            let at = finger.place();
            assert!(at > last && at - last < 0.25, "{size}: {last} {at}");
            last = at;
        }
        // Caught on its way it stays under the finger, and goes back down with it.
        let on_the_way = pos2(size.x / 2.0, size.y * 0.8);
        finger.frame(Finger::events(TouchPhase::Start, on_the_way));
        finger.frame(Finger::events(TouchPhase::Move, on_the_way + vec2(0.0, 12.0)));
        let caught = finger.place();
        assert!(caught > last && caught < 0.99, "{size}: {last} {caught}");
        finger.frame(Finger::events(TouchPhase::Move, on_the_way + vec2(0.0, 12.0)));
        finger.rest(5);
        assert!((finger.place() - caught).abs() < 0.02, "{size}: {caught} {}", finger.place());
        let down = vec2(0.0, 12.0 + size.y * 0.1);
        finger.frame(Finger::events(TouchPhase::Move, on_the_way + down));
        assert!(finger.place() < caught - 0.05, "{size}: {caught} {}", finger.place());
        // The system takes the finger away: it goes where it was going to be.
        finger.frame(Finger::events(TouchPhase::Cancel, on_the_way + down));
        finger.rest(40);
        assert_eq!(finger.place(), 0.0, "{size}");
        finger.swipe(title, vec2(0.0, -400.0));
        // A quick throw closes it, however short.
        assert!(finger.app.lyrics_fullscreen.is_some(), "{size}");
        assert_eq!(finger.place(), 1.0);
        let cover = finger.cover();
        finger.frame(Finger::events(TouchPhase::Start, cover));
        for step in 1..=5 {
            finger.frame(Finger::events(TouchPhase::Move, cover + vec2(0.0, 18.0 * step as f32)));
        }
        finger.frame(Finger::events(TouchPhase::End, cover + vec2(0.0, 90.0)));
        finger.rest(30);
        assert!(finger.app.lyrics_fullscreen.is_none(), "{size}");
        assert_eq!(finger.place(), 0.0);
        finger.app.backend.shutdown();
    }
}

#[test]
fn pages_panels_and_the_player_come_to_rest() {
    let mut finger = Finger::new("touch-rest", SCREENS[0], "home", None);
    finger.app.toasts.clear();
    if let Some(remote) = &mut finger.app.remote {
        remote.state.is_playing = false;
    }
    finger.app.local.playback = crate::player::Playback::Paused;
    let quiet = |finger: &mut Finger, what: &str| {
        assert!(finger.repaint.is_zero(), "{what} moves");
        finger.comes_to_rest(what);
    };
    finger.rest(60);
    for (what, action) in [
        ("a page", Action::Open(Page::Playlist("pl1".into()))),
        ("the way back", Action::Back),
        ("the queue", Action::ToggleQueuePanel),
        ("the queue closed", Action::ToggleQueuePanel),
        ("the devices", Action::ToggleDevicesPopup),
        ("the devices closed", Action::ToggleDevicesPopup),
        ("the player", Action::SetLyricsFullscreen(true)),
        ("the player closed", Action::SetLyricsFullscreen(false)),
    ] {
        finger.app.actions.push(action);
        finger.rest(3);
        if what == "the devices" {
            // A wheel turns there as long as it looks for more of them.
            finger.rest(20);
        } else {
            quiet(&mut finger, what);
        }
    }
    finger.app.backend.shutdown();
}

#[test]
fn nothing_is_drawn_on_after_a_gesture() {
    let mut finger = Finger::new("touch-idle", SCREENS[0], "playlist:pl1", None);
    finger.app.toasts.clear();
    if let Some(remote) = &mut finger.app.remote {
        remote.state.is_playing = false;
    }
    finger.app.local.playback = crate::player::Playback::Paused;
    let (name, _) = unliked(&finger.app);
    let at = finger.song(&name).center();
    for way in [vec2(50.0, 0.0), vec2(-50.0, 0.0)] {
        finger.swipe(at, way);
        finger.swipe(pos2(140.0, 754.0), way / 2.0);
        finger.swipe(pos2(140.0, 754.0), vec2(0.0, -60.0));
    }
    finger.comes_to_rest("a gesture");
    finger.app.backend.shutdown();
}

#[test]
fn a_mouse_that_a_new_window_size_moved_is_no_mouse() {
    let mut finger = Finger::new("touch-resize", SCREENS[0], "playlist:pl1", None);
    finger.size.y -= 32.0;
    finger.frame(vec![Event::PointerMoved(pos2(500.0, 300.0))]);
    assert!(crate::touch::active(&finger.ctx));
    finger.rest(100);
    finger.frame(vec![Event::PointerMoved(pos2(510.0, 300.0))]);
    assert!(!crate::touch::active(&finger.ctx), "somebody moves it");
    finger.app.backend.shutdown();
}

/// The heights of the row of `song` in the queue panel, frame by frame while something changes.
fn heights(finger: &mut Finger, song: &str, frames: usize) -> Vec<f32> {
    let panel = Rect::from_min_max(pos2(finger.size.x - 330.0, 60.0), pos2(finger.size.x, finger.size.y - 92.0));
    let mut heights = Vec::new();
    for _ in 0..frames {
        finger.frame(vec![]);
        heights.extend(finger.painted(song, panel).first().map(|(at, _)| at.y));
    }
    heights
}

#[test]
fn the_queue_closes_and_opens_its_gaps_without_a_jump() {
    let mut finger = Finger::new("touch-queue-gap", SCREENS[0], "playlist:pl1", Some("queue"));
    seed_queued_songs(&mut finger.app);
    finger.rest(60);
    let start = heights(&mut finger, "Queued 2", 1)[0];
    let row = finger.song("Queued 0").center();
    finger.pull(row, vec2(-120.0, 0.0));
    finger.frame(Finger::events(TouchPhase::End, row - vec2(120.0, 0.0)));
    let way = heights(&mut finger, "Queued 2", 40);
    let row_height = crate::theme::COMPACT_ROW_HEIGHT;
    assert!((start - way[0]).abs() < row_height * 0.5, "it starts where it was: {start} {way:?}");
    assert!(way.windows(2).all(|pair| pair[1] <= pair[0] && pair[0] - pair[1] < row_height * 0.5), "{way:?}");
    assert!(way[0] - way[39] > row_height * 0.5 && way[30] == way[39], "{way:?}");
    // One more makes room again.
    let (_, uri) = unliked(&finger.app);
    finger.app.actions.push(Action::AddToQueue { uri, label: "One more".into() });
    finger.comes_to_rest("the queue");
    finger.app.backend.shutdown();
}

#[test]
fn a_page_fades_into_the_next_and_back() {
    let mut finger = Finger::new("touch-page", SCREENS[0], "home", None);
    finger.rest(30);
    let page = Rect::from_min_max(pos2(200.0, 60.0), pos2(1280.0, 700.0));
    let home = "Made for you";
    assert_eq!(finger.painted(home, page).len(), 1);
    let at = finger.painted(home, page)[0].0;
    for back in [false, true] {
        finger.app.actions.push(if back { Action::Back } else { Action::Open(Page::Playlist("pl1".into())) });
        finger.frame(vec![]);
        let mut strengths = Vec::new();
        for _ in 0..30 {
            finger.frame(vec![]);
            let painted = finger.painted(home, page);
            assert!(painted.iter().all(|(now, _)| (now.y - at.y).abs() < 1.0 && (now.x - at.x).abs() <= 37.0));
            strengths.push(painted.first().map_or(0.0, |(_, opacity)| *opacity));
        }
        let order = |pair: &[f32]| if back { pair[1] >= pair[0] } else { pair[1] <= pair[0] };
        assert!(strengths.windows(2).all(order), "{back}: {strengths:?}");
        assert!(strengths.iter().filter(|strength| **strength > 0.02 && **strength < 0.98).count() >= 4, "{strengths:?}");
        assert_eq!(strengths[29], if back { 1.0 } else { 0.0 });
    }
    assert_eq!(finger.painted(home, page), [(at, 1.0)]);
    finger.app.backend.shutdown();
}

#[test]
fn one_song_leaves_the_way_the_finger_sent_it_and_the_next_comes_after_it() {
    let mut finger = Finger::new("touch-swap", SCREENS[0], "home", None);
    finger.rest(30);
    let bar = Rect::from_min_max(pos2(-400.0, 708.0), pos2(500.0, 800.0));
    let old = finger.app.now_playing().unwrap().title;
    let (rest, _) = finger.painted(&old, bar)[0];
    let title = pos2(140.0, 754.0);
    finger.pull(title, vec2(-120.0, 0.0));
    let held = finger.painted(&old, bar)[0].0.x;
    assert!(held < rest.x - 80.0);
    finger.frame(Finger::events(TouchPhase::End, title - vec2(120.0, 0.0)));
    finger.frame(vec![]);
    let new = finger.app.now_playing().unwrap().title;
    assert_ne!(new, old);
    let mut last = f32::INFINITY;
    for _ in 0..30 {
        for (at, _) in finger.painted(&old, bar) {
            assert!(at.x <= held + 2.0, "{} {held}", at.x);
        }
        if let Some((at, _)) = finger.painted(&new, bar).first() {
            assert!(at.x <= last && at.x >= rest.x - 1.0, "{} {last}", at.x);
            last = at.x;
        }
        finger.frame(vec![]);
    }
    assert_eq!(finger.painted(&new, bar), [(rest, 1.0)]);
    assert!(finger.painted(&old, bar).is_empty());
    finger.app.backend.shutdown();
}

#[test]
fn a_mouse_and_less_motion_have_it_at_once() {
    for less in [false, true] {
        let mut finger = Finger::new(&format!("touch-still-{less}"), SCREENS[0], "home", None);
        if less {
            finger.app.motion.set(true);
            crate::motion::apply(&finger.ctx, true);
        } else {
            finger.rest(100);
            finger.frame(vec![Event::PointerMoved(pos2(500.0, 300.0))]);
            finger.frame(vec![Event::PointerMoved(pos2(510.0, 300.0))]);
            assert!(!crate::touch::active(&finger.ctx));
        }
        finger.rest(3);
        let page = Rect::from_min_max(pos2(260.0, 60.0), pos2(1280.0, 700.0));
        assert_eq!(finger.painted("Made for you", page).len(), 1);
        finger.app.actions.push(Action::Open(Page::Playlist("pl1".into())));
        finger.rest(2);
        assert!(finger.painted("Made for you", page).is_empty(), "{less}");
        finger.app.backend.shutdown();
    }
}

/// Since 0.19 a mouse drags an album from its card and gets arrows over a shelf. A finger that starts on a card still
/// moves the shelf, takes no album along and opens nothing.
#[test]
fn a_shelf_follows_a_finger_that_starts_on_an_album() {
    for size in [SCREENS[0], SCREENS[1]] {
        let mut finger = Finger::new("touch-shelf", size, "home", None);
        let heading = |finger: &Finger| {
            finger.words.iter().find(|(text, ..)| text == "New releases").map(|(_, at, ..)| *at)
        };
        for _ in 0..12 {
            if heading(&finger).is_some_and(|at| at.y < size.y - 400.0) {
                break;
            }
            finger.swipe(pos2(size.x * 0.6, size.y * 0.7), vec2(0.0, -120.0));
            finger.rest(60);
        }
        let top = heading(&finger).expect("the shelf of new albums");
        let shelf = Rect::from_min_max(pos2(top.x - 2000.0, top.y + 30.0), pos2(size.x, top.y + 290.0));
        let places = |finger: &Finger| {
            finger.words.iter().filter(|(_, at, ..)| shelf.contains(*at)).map(|(text, at, ..)| (text.clone(), at.x)).collect::<Vec<_>>()
        };
        let before = places(&finger);
        finger.pull(pos2(top.x + 300.0, top.y + 120.0), vec2(-200.0, 5.0));
        assert!(!egui::DragAndDrop::has_any_payload(&finger.ctx), "{size}: nothing is carried");
        let after = places(&finger);
        // The next shelf's heading may stand within the place as well: the furthest way is that of a card.
        let way = before
            .iter()
            .filter_map(|(name, from)| after.iter().find(|(other, _)| other == name).map(|(_, to)| from - to))
            .fold(0.0, f32::max);
        assert!(way > 120.0, "{size}: the cards went {way} of 200, {before:?} to {after:?}");
        finger.frame(Finger::events(TouchPhase::End, pos2(top.x + 100.0, top.y + 125.0)));
        finger.rest(30);
        assert_eq!(*finger.app.page(), Page::Home, "{size}: nothing is opened");
        finger.app.backend.shutdown();
    }
}
