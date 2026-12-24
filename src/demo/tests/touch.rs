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
}

const SCREENS: [Vec2; 3] = [vec2(1280.0, 800.0), vec2(800.0, 1280.0), vec2(640.0, 800.0)];

impl Finger {
    fn new(name: &str, size: Vec2, page: &str, show: Option<&str>) -> Self {
        let (ctx, mut app) = accessible_app(name);
        app.backend.set_offline(true);
        apply_flags(&mut app, Some(page), show);
        let mut finger = Self { ctx, app, size, time: 0.0, tree: None, repaint: Default::default() };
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
        self.tree = output.platform_output.accesskit_update.or(self.tree.take());
        self.repaint = output.viewport_output.values().map(|view| view.repaint_delay).min().unwrap();
    }

    fn rest(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(vec![]);
        }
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
    finger.rest(60);
    assert!(finger.repaint > std::time::Duration::from_millis(100), "{:?}", finger.repaint);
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
