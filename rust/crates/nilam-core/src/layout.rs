//! Where the cards go. Pure arithmetic over rectangles, in device-independent
//! pixels, so every screen shape can be checked without borrowing laptops.

/// The cards, in the order they are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CardId {
    Clock,
    Weather,
    Media,
    System,
    Battery,
    Notes,
    DayBanner,
}

impl CardId {
    pub const ALL: [Self; 7] = [
        Self::Clock,
        Self::Weather,
        Self::Media,
        Self::System,
        Self::Battery,
        Self::Notes,
        Self::DayBanner,
    ];

    /// The name in `settings.json` and `layout.json`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Clock => "Clock",
            Self::Weather => "Weather",
            Self::Media => "Media",
            Self::System => "System",
            Self::Battery => "Battery",
            Self::Notes => "Notes",
            Self::DayBanner => "DayBanner",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|card| card.name() == name)
    }

    /// Two units wide, with a row to itself.
    const fn is_wide(self) -> bool {
        matches!(self, Self::Media | Self::Notes)
    }

    #[must_use]
    pub const fn size(self) -> (f64, f64) {
        match self {
            Self::DayBanner => (BANNER_WIDTH, BANNER_HEIGHT),
            _ if self.is_wide() => (BLOCK_WIDTH, UNIT),
            _ => (UNIT, UNIT),
        }
    }
}

// A 160px unit with 16px gutters. Small cards are one unit, medium cards span
// two; rows two units wide stack into a block at the right of the work area.
pub const UNIT: f64 = 160.0;
pub const GUTTER: f64 = 16.0;
const PITCH: f64 = UNIT + GUTTER;
const BLOCK_WIDTH: f64 = UNIT * 2.0 + GUTTER;
/// The least gap to the work area's edge.
const EDGE: f64 = 8.0;
const RIGHT_MARGIN: f64 = 40.0;

// The banner ignores the grid: a bare line of text at the top centre, in a
// window of fixed size so its place is known before anything is measured.
pub const BANNER_WIDTH: f64 = 760.0;
pub const BANNER_HEIGHT: f64 = 92.0;
const BANNER_TOP: f64 = 28.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub left: f64,
    pub top: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    #[must_use]
    pub const fn new(left: f64, top: f64, width: f64, height: f64) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }

    #[must_use]
    pub fn right(&self) -> f64 {
        self.left + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }

    fn overlap_area(&self, other: &Self) -> f64 {
        let width = self.right().min(other.right()) - self.left.max(other.left);
        let height = self.bottom().min(other.bottom()) - self.top.max(other.top);
        if width < 0.0 || height < 0.0 {
            0.0
        } else {
            width * height
        }
    }

    /// Nudged so that it lies fully inside `area`.
    fn inside(&self, area: &Self) -> Self {
        Self {
            left: area.left.max(self.left.min(area.right() - self.width)),
            top: area.top.max(self.top.min(area.bottom() - self.height)),
            ..*self
        }
    }
}

/// Everything sits on an 8px grid.
#[must_use]
pub fn snap(v: f64) -> f64 {
    (v / 8.0).round_ties_even() * 8.0
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// The default spot for each card.
    pub cards: Vec<(CardId, Rect)>,
    /// How wide the banner's word may be before it must shrink.
    pub banner_max_text_width: f64,
}

impl Plan {
    #[must_use]
    pub fn spot(&self, card: CardId) -> Option<Rect> {
        self.cards
            .iter()
            .find(|(id, _)| *id == card)
            .map(|(_, rect)| *rect)
    }
}

/// Default positions for the given cards on a work area.
///
/// On a screen tall enough for every row this is one block, vertically centred
/// at the right edge. On a shorter one - 1080p at 150% leaves 672px, the block
/// needs 688 - the rows are split evenly across blocks side by side, below the
/// banner, instead of being squeezed until they overlap.
#[must_use]
pub fn plan(area: Rect, cards: &[CardId]) -> Plan {
    let rows = rows(cards);
    let banner = cards.contains(&CardId::DayBanner);
    let row_count = count(rows.len());

    let min_x = snap(area.left + EDGE);
    let min_y = snap(area.top + EDGE);
    let banner_x = min_x.max(snap(area.left + (area.width - BANNER_WIDTH) / 2.0));
    let banner_y = snap(area.top + BANNER_TOP);

    let fits = ((area.height - 2.0 * EDGE + GUTTER) / PITCH).floor().max(1.0);
    let blocks = if row_count <= fits {
        1.0
    } else {
        (row_count / fits).ceil()
    };
    let per_block = (row_count / blocks).ceil();
    let block_height = per_block * UNIT + (per_block - 1.0).max(0.0) * GUTTER;

    // Anchored to the work area rather than the screen, so a taskbar on any
    // edge is respected.
    let mut right = snap(area.right() - RIGHT_MARGIN - BLOCK_WIDTH);
    let mut top = snap(area.top + (area.height - block_height) / 2.0);
    if blocks > 1.0 {
        // Several blocks reach in towards the middle of the screen, where the
        // banner is, so they start below it.
        if banner {
            top = top.max(snap(banner_y + BANNER_HEIGHT + GUTTER));
        }
        let lowest = ((area.bottom() - EDGE - block_height) / 8.0).floor() * 8.0;
        top = top.min(lowest);
    }

    let mut left = right - (blocks - 1.0) * (BLOCK_WIDTH + GUTTER);
    if left < min_x {
        right += min_x - left;
        left = min_x;
    }
    debug_assert!(right >= left);
    let top = top.max(min_y);

    let mut plan = Plan::default();
    for (r, row) in rows.iter().enumerate() {
        let block = (count(r) / per_block).floor();
        let x = left + block * (BLOCK_WIDTH + GUTTER);
        let y = top + (count(r) - block * per_block) * PITCH;
        for (c, &card) in row.iter().enumerate() {
            let (width, height) = card.size();
            plan.cards
                .push((card, Rect::new(x + count(c) * PITCH, y, width, height)));
        }
    }

    let centre = area.left + area.width / 2.0;
    let mut max_text = BANNER_WIDTH.min(area.width - 2.0 * EDGE);
    if !rows.is_empty() && top < banner_y + BANNER_HEIGHT + GUTTER {
        // The grid shares the banner's band of the screen: the limit for a
        // centred word is twice its distance from the centre to the grid's left
        // edge, less a gutter.
        max_text = max_text.min((left - GUTTER - centre) * 2.0);
    }
    plan.banner_max_text_width = max_text.max(0.0);

    if banner {
        plan.cards.push((
            CardId::DayBanner,
            Rect::new(banner_x, banner_y, BANNER_WIDTH, BANNER_HEIGHT),
        ));
    }
    plan
}

#[expect(clippy::cast_precision_loss, reason = "a handful of cards")]
fn count(n: usize) -> f64 {
    n as f64
}

/// Rows two units wide, in the order given: small cards pair up, a wide card
/// takes a row to itself.
fn rows(cards: &[CardId]) -> Vec<Vec<CardId>> {
    let mut rows: Vec<Vec<CardId>> = Vec::new();
    let mut open = false;
    for &card in cards.iter().filter(|&&c| c != CardId::DayBanner) {
        match rows.last_mut() {
            Some(row) if open && !card.is_wide() => {
                row.push(card);
                open = false;
            }
            _ => {
                rows.push(vec![card]);
                open = !card.is_wide();
            }
        }
    }
    rows
}

/// Where a card with a saved position actually goes.
///
/// A saved position is a point in Windows' virtual desktop, which shifts when a
/// monitor is added, removed or rearranged. If at least half the card still
/// lands on some work area it stays there, nudged fully on screen. Otherwise it
/// goes back to its default spot rather than being left stranded.
#[must_use]
pub fn fit(card: Rect, home: Rect, areas: &[Rect]) -> Rect {
    let mut best: Option<(&Rect, f64)> = None;
    for area in areas {
        let overlap = card.overlap_area(area);
        if overlap > best.map_or(0.0, |(_, most)| most) {
            best = Some((area, overlap));
        }
    }
    match (best, areas.first()) {
        (Some((area, overlap)), _) if overlap >= card.width * card.height * 0.5 => card.inside(area),
        (_, Some(primary)) => home.inside(primary),
        (_, None) => home,
    }
}

/// Where a card goes when the cards are built or the screens change.
///
/// Only a spot the user dragged a card to is ever saved, and that spot is kept
/// by [`fit`]. A card nobody moved takes its default for the screen as it is
/// now, so the same cards sit at the right edge of a laptop and of a bigger
/// monitor alike.
#[must_use]
pub fn place(dragged: Option<Point>, home: Rect, areas: &[Rect]) -> Rect {
    let spot = dragged.map_or(home, |p| Rect {
        left: p.left,
        top: p.top,
        ..home
    });
    fit(spot, home, areas)
}

/// The search box: how wide, and where it opens on a monitor's work area.
pub const SEARCH_WIDTH: f64 = 640.0;

/// In the middle, a little above it. A long list on a short screen pushes the
/// box up, so that its last row can still be read.
#[must_use]
pub fn search_box(area: Rect, height: f64) -> Point {
    const DOWN: f64 = 0.22;
    const MARGIN: f64 = 12.0;
    let lowest = area.bottom() - height - MARGIN;
    Point {
        left: area.left + ((area.width - SEARCH_WIDTH) / 2.0).max(0.0),
        top: (area.top + area.height * DOWN).min(lowest).max(area.top),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Work areas in device-independent pixels. 1280x672 is 1080p at 150%, where
    /// the notes card once sat 8 units over the row above it.
    const SCREENS: [(f64, f64); 11] = [
        (1280.0, 752.0),
        (1280.0, 672.0),
        (1097.14, 569.14),
        (1152.0, 672.0),
        (1366.0, 720.0),
        (1920.0, 1032.0),
        (1536.0, 816.0),
        (1024.0, 552.0),
        (800.0, 552.0),
        (3840.0, 2112.0),
        (1280.0, 400.0),
    ];

    #[test]
    fn nothing_overlaps_on_any_common_screen() {
        for (width, height) in SCREENS {
            let area = Rect::new(0.0, 0.0, width, height);
            let plan = plan(area, &CardId::ALL);
            assert_eq!(
                plan.cards.len(),
                CardId::ALL.len(),
                "every card placed at {width}x{height}"
            );

            // The banner's window is mostly transparent and may lie over a card;
            // what has to stay clear is the band its word can occupy.
            let banner = plan.spot(CardId::DayBanner).unwrap();
            let text = plan.banner_max_text_width;
            let word = Rect::new(
                banner.left + (banner.width - text) / 2.0,
                banner.top,
                text,
                banner.height,
            );

            let cards: Vec<_> = plan
                .cards
                .iter()
                .filter(|(id, _)| *id != CardId::DayBanner)
                .collect();
            for (i, (a, spot)) in cards.iter().enumerate() {
                assert_eq!(
                    spot.inside(&area),
                    *spot,
                    "{a:?} is on screen at {width}x{height}"
                );
                assert!(
                    spot.overlap_area(&word) == 0.0,
                    "the word reaches {a:?} at {width}x{height}"
                );
                for (b, other) in &cards[i + 1..] {
                    assert!(
                        spot.overlap_area(other) == 0.0,
                        "{a:?} overlaps {b:?} at {width}x{height}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_stranded_card_goes_home() {
        let screen = Rect::new(0.0, 0.0, 1280.0, 752.0);
        let home = Rect::new(904.0, 32.0, 160.0, 160.0);
        assert_eq!(
            place(
                Some(Point {
                    left: 2000.0,
                    top: 100.0
                }),
                home,
                &[screen]
            ),
            home
        );
        assert_eq!(
            place(
                Some(Point {
                    left: -40.0,
                    top: 100.0
                }),
                home,
                &[screen]
            )
            .left,
            0.0
        );
    }

    #[test]
    fn the_search_box_moves_up_for_a_long_list() {
        let area = Rect::new(-1280.0, 40.0, 1280.0, 700.0);
        let at = |height| search_box(area, height);
        assert_eq!((at(66.0).left, at(66.0).top), (-960.0, 194.0));
        assert_eq!(at(524.0).top, 194.0, "just fits");
        assert_eq!(at(574.0).top, 154.0);
        assert_eq!(at(900.0).top, 40.0, "never above the top");
        assert_eq!(search_box(Rect::new(8.0, 0.0, 600.0, 400.0), 66.0).left, 8.0);
    }
}
