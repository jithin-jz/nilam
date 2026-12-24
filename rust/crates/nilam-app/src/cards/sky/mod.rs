//! The weather's icons, which move.
//!
//! Shapes and movements are those of Meteocons, drawn here because all they need is
//! a shift, a turn and a fade. They are slower where the original would catch the
//! eye all day: this is a desktop, not a page somebody visits.

mod shapes;

use std::f32::consts::TAU;
use std::sync::LazyLock;

use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::platform::canvas::{Area, Canvas, Color, Ink};
use crate::platform::shape::Shape;

/// The side of the square the shapes are made for.
const VIEW: f32 = 128.0;
const STROKE: f32 = 4.0;

/// After as many seconds every icon is back where it began.
pub const CYCLE: f64 = 24.0;
/// The moment that shows everything there is in every icon, for one that rests.
pub const REST: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    ClearDay,
    ClearNight,
    PartlyCloudyDay,
    PartlyCloudyNight,
    Cloudy,
    Overcast,
    Fog,
    Drizzle,
    Rain,
    Sleet,
    Snow,
    Thunder,
    ThunderAndHail,
}

struct Shapes {
    rays: Shape,
    moon: Shape,
    small_rays: Shape,
    small_moon: Shape,
    cloud: Shape,
    open_cloud: Shape,
    far_cloud: Shape,
    around_cloud: Shape,
    bolt: Shape,
    flake: Shape,
}

static SHAPES: LazyLock<Shapes> = LazyLock::new(|| {
    // All of them can be read, says a test.
    let read = |path| Shape::parse(path).unwrap_or_default();
    Shapes {
        rays: read(shapes::RAYS),
        moon: read(shapes::MOON),
        small_rays: read(shapes::SMALL_RAYS),
        small_moon: read(shapes::SMALL_MOON),
        cloud: read(shapes::CLOUD),
        open_cloud: read(shapes::OPEN_CLOUD),
        far_cloud: read(shapes::FAR_CLOUD),
        around_cloud: read(shapes::AROUND_CLOUD),
        bolt: read(shapes::BOLT),
        flake: read(shapes::FLAKE),
    }
});

impl Sky {
    /// For a WMO weather code. The words for it are in `nilam_core::weather`.
    pub fn of(code: i32, is_day: bool) -> Self {
        match (code, is_day) {
            (0 | 1, true) => Self::ClearDay,
            (0 | 1, false) => Self::ClearNight,
            (2, true) => Self::PartlyCloudyDay,
            (2, false) => Self::PartlyCloudyNight,
            (3, _) => Self::Overcast,
            (45 | 48, _) => Self::Fog,
            (51 | 53 | 55, _) => Self::Drizzle,
            (56 | 57 | 66 | 67, _) => Self::Sleet,
            (61 | 63 | 65 | 80..=82, _) => Self::Rain,
            (71 | 73 | 75 | 77 | 85 | 86, _) => Self::Snow,
            (95, _) => Self::Thunder,
            (96 | 99, _) => Self::ThunderAndHail,
            _ => Self::Cloudy,
        }
    }

    /// Milliseconds from one picture to the next. Most of what a picture costs is
    /// Windows putting it on the screen, so there are no more than it takes.
    pub fn pace(self) -> u32 {
        match self {
            Self::Drizzle | Self::Rain | Self::Sleet | Self::Snow | Self::Thunder | Self::ThunderAndHail => {
                66
            }
            _ => 100,
        }
    }

    /// Fills the square `area` with how the icon looks after so many seconds.
    pub fn paint(self, canvas: &Canvas, area: Area, seconds: f32, color: Color) -> Result<()> {
        let place = Matrix3x2 {
            m31: area.left,
            m32: area.top,
            ..Matrix3x2::scale(area.width / VIEW, area.width / VIEW)
        };
        canvas.moved(&place, |canvas| {
            Scene {
                canvas,
                seconds,
                color,
            }
            .paint(self)
        })
    }
}

struct Scene<'a> {
    canvas: &'a Canvas<'a>,
    seconds: f32,
    color: Color,
}

impl Scene<'_> {
    fn paint(&self, sky: Sky) -> Result<()> {
        let shapes = &*SHAPES;
        match sky {
            Sky::ClearDay => self.sun(Vector2 { x: 64.0, y: 64.0 }, 18.0, &shapes.rays, true),
            Sky::ClearNight => self.rocking(Vector2 { x: 63.6, y: 64.2 }, |canvas| {
                canvas.outline(&shapes.moon, STROKE, self.color)
            }),
            Sky::PartlyCloudyDay => {
                self.behind_cloud(|| self.sun(Vector2 { x: 39.0, y: 51.0 }, 9.0, &shapes.small_rays, false))?;
                self.cloud(&shapes.cloud)
            }
            Sky::PartlyCloudyNight => {
                self.behind_cloud(|| {
                    self.rocking(Vector2 { x: 37.0, y: 47.0 }, |canvas| {
                        canvas.fill(&shapes.small_moon, self.color)
                    })
                })?;
                self.cloud(&shapes.cloud)
            }
            Sky::Cloudy => self.cloud(&shapes.cloud),
            Sky::Overcast => {
                self.behind_cloud(|| {
                    let up = Matrix3x2::translation(0.0, -3.0);
                    self.canvas
                        .moved(&up, |canvas| canvas.fill(&shapes.far_cloud, self.color))
                })?;
                self.cloud(&shapes.cloud)
            }
            Sky::Fog => {
                self.cloud(&shapes.open_cloud)?;
                for (y, late) in [(95.0, 0.0), (103.0, 0.2)] {
                    let x = 3.0 * swing(self.seconds - late);
                    line(self.canvas, (40.0 + x, y), (88.0 + x, y), 3.0, self.color)?;
                }
                Ok(())
            }
            Sky::Drizzle => {
                self.cloud(&shapes.open_cloud)?;
                self.drops(87.0, 3.0)
            }
            Sky::Rain => {
                self.cloud(&shapes.open_cloud)?;
                self.drops(83.0, 12.0)
            }
            Sky::Sleet => {
                self.cloud(&shapes.open_cloud)?;
                self.flakes()?;
                self.drops(88.0, 3.0)
            }
            Sky::Snow => {
                self.cloud(&shapes.open_cloud)?;
                self.flakes()
            }
            Sky::Thunder => {
                self.cloud(&shapes.open_cloud)?;
                self.lightning()
            }
            Sky::ThunderAndHail => {
                self.cloud(&shapes.open_cloud)?;
                self.falling([0.0, 0.3, 0.6], 12.0, |canvas, color| {
                    canvas.fill_rounded(Area::new(49.0, 86.0, 6.0, 6.0), 3.0, color)
                })?;
                self.lightning()
            }
        }
    }

    fn sun(&self, middle: Vector2, radius: f32, rays: &Shape, hollow: bool) -> Result<()> {
        /// Seconds from one ray to the next. There are eight of them.
        const STEP: f32 = 3.0;
        let Vector2 { x, y } = middle;
        let disc = Area::new(x - radius, y - radius, 2.0 * radius, 2.0 * radius);
        if hollow {
            self.canvas.stroke_rounded(disc, radius, STROKE, self.color)?;
        } else {
            self.canvas.fill_rounded(disc, radius, self.color)?;
        }
        let turn = Matrix3x2::rotation_around(45.0 * self.seconds / STEP, middle);
        self.canvas.moved(&turn, |canvas| canvas.fill(rays, self.color))
    }

    /// For the moon, six degrees to either side.
    fn rocking(&self, middle: Vector2, draw: impl FnOnce(&Canvas) -> Result<()>) -> Result<()> {
        let degrees = 12.0 * swing(self.seconds) - 6.0;
        self.canvas
            .moved(&Matrix3x2::rotation_around(degrees, middle), draw)
    }

    /// Up and down, as a cloud goes.
    fn drift(&self) -> Matrix3x2 {
        Matrix3x2::translation(0.0, -3.0 * swing(self.seconds))
    }

    fn cloud(&self, shape: &Shape) -> Result<()> {
        self.canvas
            .moved(&self.drift(), |canvas| canvas.fill(shape, self.color))
    }

    /// Leaves out what the whole cloud has in front of it.
    fn behind_cloud(&self, draw: impl FnOnce() -> Result<()>) -> Result<()> {
        self.canvas
            .within(&SHAPES.around_cloud, &self.drift(), |_| draw())
    }

    /// Three of the same that fall one after another, each `apart` from the last and
    /// so many seconds late.
    fn falling(&self, late: [f32; 3], apart: f32, draw: impl Fn(&Canvas, Color) -> Result<()>) -> Result<()> {
        const FAR: f32 = 20.0;
        /// Of the way, to appear in and to be gone in.
        const FADE: f32 = 0.15;
        let mut x = 0.0;
        for late in late {
            let way = (self.seconds - late).rem_euclid(1.0);
            let there = (way.min(1.0 - way) / FADE).min(1.0);
            // Close to the original's curve, which starts slow.
            let down = Matrix3x2::translation(x, FAR * way.powf(1.7));
            self.canvas
                .moved(&down, |canvas| draw(canvas, self.color.faded(there)))?;
            x += apart;
        }
        Ok(())
    }

    fn drops(&self, top: f32, long: f32) -> Result<()> {
        self.falling([0.0, 0.4, 0.8], 12.0, |canvas, color| {
            line(canvas, (52.0, top), (52.0, top + long), STROKE, color)
        })
    }

    fn flakes(&self) -> Result<()> {
        self.falling([0.2, 0.7, 0.2], 15.0, |canvas, color| {
            canvas.fill(&SHAPES.flake, color)
        })
    }

    /// Flickers for a moment, then stays for a while.
    fn lightning(&self) -> Result<()> {
        const EVERY: f32 = 6.0;
        const FLICKER: [(f32, f32); 8] = [
            (0.50, 1.0),
            (0.66, 0.0),
            (0.84, 1.0),
            (1.00, 0.0),
            (1.14, 1.0),
            (1.26, 0.0),
            (1.34, 1.0),
            (EVERY, 1.0),
        ];
        let now = self.seconds.rem_euclid(EVERY);
        let mut there = 1.0;
        for pair in FLICKER.windows(2) {
            if let [(from, a), (to, b)] = *pair
                && (from..to).contains(&now)
            {
                there = a + (b - a) * (now - from) / (to - from);
            }
        }
        self.canvas.fill(&SHAPES.bolt, self.color.faded(there))
    }
}

fn line(canvas: &Canvas, from: (f32, f32), to: (f32, f32), width: f32, color: Color) -> Result<()> {
    let [from, to] = [from, to].map(|(x, y)| Vector2 { x, y });
    canvas.path(from, &[to], width, Ink::Solid(color))
}

/// From 0 to 1 and back, gently, in three seconds.
fn swing(seconds: f32) -> f32 {
    (1.0 - (TAU * seconds / 3.0).cos()) / 2.0
}

#[cfg(test)]
pub(super) const ALL: [Sky; 13] = [
    Sky::ClearDay,
    Sky::ClearNight,
    Sky::PartlyCloudyDay,
    Sky::PartlyCloudyNight,
    Sky::Cloudy,
    Sky::Overcast,
    Sky::Fog,
    Sky::Drizzle,
    Sky::Rain,
    Sky::Sleet,
    Sky::Snow,
    Sky::Thunder,
    Sky::ThunderAndHail,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_can_be_read() {
        for path in [
            shapes::RAYS,
            shapes::MOON,
            shapes::SMALL_RAYS,
            shapes::SMALL_MOON,
            shapes::CLOUD,
            shapes::OPEN_CLOUD,
            shapes::FAR_CLOUD,
            shapes::AROUND_CLOUD,
            shapes::BOLT,
            shapes::FLAKE,
        ] {
            assert!(Shape::parse(path).is_some(), "{path}");
        }
    }

    #[test]
    fn the_icon_goes_with_the_words() {
        assert_eq!(Sky::of(0, true), Sky::ClearDay);
        assert_eq!(Sky::of(1, false), Sky::ClearNight);
        assert_eq!(Sky::of(3, true), Sky::Overcast);
        assert_eq!(Sky::of(82, true), Sky::Rain);
        assert_eq!(Sky::of(99, false), Sky::ThunderAndHail);
        assert_eq!(Sky::of(12, true), Sky::Cloudy);
    }
}
