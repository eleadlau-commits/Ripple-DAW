//! The arrangement view of a 500-track song in iced (retained widgets, on wgpu): one canvas
//! draws the visible part of the song each frame (iced's frames subscription drives it). Plays
//! the shared script once, writes its report and closes (`--hold` keeps it open, looping).

// Visible lanes are a range of track indices: indexing reads plainer than skip/take here.
#![allow(clippy::needless_range_loop)]

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke, Text};
use iced::{
    alignment, window, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Size,
    Subscription, Task, Theme,
};
use ripple_ui_proto::*;
use std::cell::Cell;
use std::time::{Duration, Instant};

struct App {
    song: Vec<Track>,
    run: Run,
    step: usize,
    size: Cell<(f32, f32)>,
    work: Cell<Duration>,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
}

fn rgb(c: [u8; 3], a: f32) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], a)
}
const LANE: Color = Color::from_rgb(
    0x10 as f32 / 255.0,
    0x12 as f32 / 255.0,
    0x18 as f32 / 255.0,
);
const LANE_ALT: Color = Color::from_rgb(
    0x0d as f32 / 255.0,
    0x0f as f32 / 255.0,
    0x14 as f32 / 255.0,
);
const RULER: Color = Color::from_rgb(
    0x0b as f32 / 255.0,
    0x0c as f32 / 255.0,
    0x10 as f32 / 255.0,
);
const HEAD: Color = Color::from_rgb(
    0x16 as f32 / 255.0,
    0x19 as f32 / 255.0,
    0x21 as f32 / 255.0,
);
const TEXT: Color = Color::from_rgb(
    0xc9 as f32 / 255.0,
    0xcf as f32 / 255.0,
    0xdb as f32 / 255.0,
);
const QUIET: Color = Color::from_rgb(
    0x5b as f32 / 255.0,
    0x60 as f32 / 255.0,
    0x70 as f32 / 255.0,
);
const OFF: Color = Color::from_rgb(
    0x22 as f32 / 255.0,
    0x26 as f32 / 255.0,
    0x30 as f32 / 255.0,
);
const PLAYHEAD: Color = Color::from_rgb(
    0x46 as f32 / 255.0,
    0xd1 as f32 / 255.0,
    0xe0 as f32 / 255.0,
);

fn boot() -> (App, Task<Message>) {
    let t = Instant::now();
    let song = song();
    let build = t.elapsed();
    (
        App {
            song,
            run: Run::new("iced", build),
            step: 0,
            size: Cell::new((0.0, 0.0)),
            work: Cell::new(Duration::ZERO),
        },
        Task::none(),
    )
}

fn update(app: &mut App, m: Message) -> Task<Message> {
    let Message::Tick = m;
    let w = app.work.replace(Duration::ZERO);
    if app.run.step > 0 && w > Duration::ZERO {
        app.run.add_work(w);
    }
    match app.run.frame() {
        Some(s) => app.step = s,
        None => {
            let (w, h) = app.size.get();
            write_report(&app.run.report(w, h, 1.0));
            if !hold() {
                return iced::exit();
            }
            app.run = Run::new("iced", Duration::ZERO);
            app.step = app.run.frame().unwrap_or(0);
        }
    }
    Task::none()
}

fn view(app: &App) -> Element<'_, Message> {
    Canvas::new(Arrange { app })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn subscription(_: &App) -> Subscription<Message> {
    window::frames().map(|_| Message::Tick)
}

struct Arrange<'a> {
    app: &'a App,
}

/// A rectangle held inside `clip` (nothing if it falls outside).
fn fill(f: &mut Frame, clip: Rectangle, x0: f32, y0: f32, x1: f32, y1: f32, c: Color) {
    let (a, b) = (x0.max(clip.x), x1.min(clip.x + clip.width));
    let (t, u) = (y0.max(clip.y), y1.min(clip.y + clip.height));
    if b > a && u > t {
        f.fill_rectangle(Point::new(a, t), Size::new(b - a, u - t), c);
    }
}

fn text(f: &mut Frame, s: String, x: f32, y: f32, size: f32, c: Color, right: bool) {
    f.fill_text(Text {
        content: s,
        position: Point::new(x, y),
        color: c,
        size: Pixels(size),
        align_x: if right {
            alignment::Horizontal::Right.into()
        } else {
            alignment::Horizontal::Left.into()
        },
        align_y: alignment::Vertical::Center,
        ..Text::default()
    });
}

impl canvas::Program<Message> for Arrange<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let started = Instant::now();
        let app = self.app;
        app.size.set((bounds.width, bounds.height));
        let mut f = Frame::new(renderer, bounds.size());
        f.fill_rectangle(Point::ORIGIN, Size::new(bounds.width, CHROME_H), RULER);
        text(
            &mut f,
            "Ripple UI prototype (iced)".into(),
            16.0,
            CHROME_H / 2.0,
            13.0,
            QUIET,
            false,
        );
        let full = Rectangle::new(
            Point::new(0.0, CHROME_H),
            Size::new(bounds.width, bounds.height - CHROME_H),
        );
        let v = view_at(app.step, full.height);
        let top = full.y;
        let tl = Rectangle::new(
            Point::new(HEAD_W, top + RULER_H),
            Size::new(full.width - HEAD_W, full.height - RULER_H),
        );
        let x_of = |b: f32| tl.x + (b - v.scroll_x) * v.ppb;
        let first = (v.scroll_y / TRACK_H).floor().max(0.0) as usize;
        let last = (((v.scroll_y + tl.height) / TRACK_H).ceil() as usize).min(TRACKS);
        let b0 = v.scroll_x.floor().max(0.0);
        let b1 = v.scroll_x + tl.width / v.ppb;

        for l in first..last {
            let y = tl.y + l as f32 * TRACK_H - v.scroll_y;
            fill(
                &mut f,
                tl,
                tl.x,
                y,
                full.width,
                y + TRACK_H,
                if l % 2 == 0 { LANE } else { LANE_ALT },
            );
        }
        let every = if v.ppb >= 12.0 { 1.0 } else { 4.0 };
        let mut b = (b0 / every).floor() * every;
        while b <= b1 {
            let a = if (b as i64) % 4 == 0 { 0.1 } else { 0.04 };
            let x = x_of(b);
            fill(
                &mut f,
                tl,
                x,
                tl.y,
                x + 1.0,
                bounds.height,
                Color::from_rgba(1.0, 1.0, 1.0, a),
            );
            b += every;
        }

        for l in first..last {
            let t = &app.song[l];
            let y = tl.y + l as f32 * TRACK_H - v.scroll_y;
            for c in &t.clips {
                if c.at + c.len < v.scroll_x || c.at > b1 {
                    continue;
                }
                let x0 = x_of(c.at);
                let x1 = x_of(c.at + c.len);
                fill(
                    &mut f,
                    tl,
                    x0,
                    y + 2.0,
                    x1,
                    y + TRACK_H - 2.0,
                    rgb(t.colour, 0.24),
                );
                fill(&mut f, tl, x0, y + 2.0, x1, y + 18.0, rgb(t.colour, 0.8));
                if x1 - x0 > 48.0 && y + 10.0 > tl.y {
                    text(
                        &mut f,
                        c.name.clone(),
                        x0.max(tl.x) + 4.0,
                        y + 10.0,
                        11.0,
                        Color::BLACK,
                        false,
                    );
                }
                let span = (c.hi - c.lo).max(1) as f32;
                let nh = ((TRACK_H - 24.0) / (span + 1.0)).max(1.5);
                for n in &c.notes {
                    let nx0 = x_of(c.at + n.t);
                    let nx1 = x_of(c.at + n.t + n.d);
                    if nx1 < tl.x || nx0 > full.width {
                        continue;
                    }
                    let ny = y + 20.0 + (c.hi - n.p) as f32 / span * (TRACK_H - 26.0 - nh);
                    fill(
                        &mut f,
                        tl,
                        nx0,
                        ny,
                        nx1.max(nx0 + 1.0),
                        ny + nh,
                        rgb(t.colour, 0.9),
                    );
                }
            }
        }

        f.fill_rectangle(Point::new(tl.x, top), Size::new(tl.width, RULER_H), RULER);
        let bars_every = ((48.0 / (4.0 * v.ppb)).ceil().max(1.0)) as i64;
        let mut bar = (b0 / 4.0).floor() as i64;
        while (bar as f32) * 4.0 <= b1 {
            let x = x_of(bar as f32 * 4.0);
            if bar % bars_every == 0 && bar >= 0 && x >= tl.x {
                text(
                    &mut f,
                    format!("{}", bar + 1),
                    x + 3.0,
                    top + 20.0,
                    11.0,
                    QUIET,
                    false,
                );
                fill(
                    &mut f,
                    Rectangle::new(Point::new(tl.x, top), Size::new(tl.width, RULER_H)),
                    x,
                    top + 30.0,
                    x + 1.0,
                    top + RULER_H,
                    QUIET,
                );
            }
            bar += 1;
        }

        let heads = Rectangle::new(Point::new(0.0, tl.y), Size::new(HEAD_W, tl.height));
        f.fill_rectangle(heads.position(), heads.size(), HEAD);
        for l in first..last {
            let t = &app.song[l];
            let y = tl.y + l as f32 * TRACK_H - v.scroll_y;
            fill(
                &mut f,
                heads,
                0.0,
                y,
                4.0,
                y + TRACK_H - 1.0,
                rgb(t.colour, 1.0),
            );
            fill(
                &mut f,
                heads,
                0.0,
                y + TRACK_H - 1.0,
                HEAD_W,
                y + TRACK_H,
                Color::from_rgb8(0x1d, 0x21, 0x2b),
            );
            if y + 14.0 > tl.y {
                text(&mut f, t.name.clone(), 12.0, y + 14.0, 12.5, TEXT, false);
                text(
                    &mut f,
                    format!("{:.1} dB", 20.0 * t.volume.log10()),
                    HEAD_W - 8.0,
                    y + 14.0,
                    11.0,
                    QUIET,
                    true,
                );
            }
            for (i, (label, on, col)) in [
                ("M", t.mute, [0xf5, 0xe6, 0x63]),
                ("S", t.solo, [0x46, 0xd1, 0xe0]),
                ("R", t.arm, [0xff, 0x4d, 0x5e]),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 12.0 + i as f32 * 24.0;
                fill(
                    &mut f,
                    heads,
                    x,
                    y + 28.0,
                    x + 20.0,
                    y + 46.0,
                    if on { rgb(col, 1.0) } else { OFF },
                );
                if y + 37.0 > tl.y {
                    text(
                        &mut f,
                        label.into(),
                        x + 6.0,
                        y + 37.0,
                        11.0,
                        if on { Color::BLACK } else { TEXT },
                        false,
                    );
                }
            }
            fill(&mut f, heads, 92.0, y + 33.0, 202.0, y + 41.0, OFF);
            fill(
                &mut f,
                heads,
                92.0,
                y + 33.0,
                92.0 + 110.0 * t.volume,
                y + 41.0,
                QUIET,
            );
            let m = meter_at(app.step, l);
            fill(
                &mut f,
                heads,
                12.0,
                y + 54.0,
                12.0 + 190.0 * m,
                y + 58.0,
                Color::from_rgb8(0x7c, 0xd9, 0x92),
            );
        }

        let px = x_of(v.playhead);
        if px >= tl.x && px <= full.width {
            f.stroke(
                &Path::line(Point::new(px, top), Point::new(px, bounds.height)),
                Stroke::default().with_color(PLAYHEAD).with_width(1.0),
            );
        }
        let g = vec![f.into_geometry()];
        app.work.set(app.work.get() + started.elapsed());
        g
    }
}

fn main() -> iced::Result {
    // SAFETY: set before any thread starts; iced reads it when it makes the surface.
    unsafe { std::env::set_var("ICED_PRESENT_MODE", "no_vsync") };
    iced::application(boot, update, view)
        .subscription(subscription)
        .window_size(Size::new(1600.0, 900.0))
        .title("Ripple UI prototype: iced")
        .theme(|_: &App| Theme::Dark)
        .run()
}
