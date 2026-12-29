//! The pattern of a material that is not one plain colour: a wood's grain, concrete, granite,
//! marble, cloth, leather, bricks. It is found by the name of the look a body wears ([`Pattern::of`]) and
//! baked on the CPU into a picture that repeats and holds only how much darker or lighter than the
//! look's own colour the material is at each place. A wood stained grey or green so has a grey or green grain, and
//! the working view and a photo show the same one.
//!
//! `s` runs along the grain and `t` across it. The picture's ends along the grain meet, and it is
//! to be mirrored across the grain, so it shows no seam.

use std::sync::OnceLock;

/// A picture's pixels along and across the grain, which changes much faster across.
pub const SIZE: [u32; 2] = [512, 1024];

/// How much stronger a photo's picture is than the screen's, in tenths.
const PHOTO_STRENGTH: i16 = 18;

/// The materials with a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pattern {
    Oak,
    Walnut,
    Beech,
    Birch,
    Pine,
    /// Pressed fibres: a fine speckle with no direction.
    Mdf,
    Concrete,
    Granite,
    Marble,
    /// A plain weave: one thread over, one under.
    Fabric,
    /// A pile that lies one way here and another there.
    Velvet,
    /// Pressed wool: short fibres lying every way.
    Felt,
    /// Small pebbles with creases between them.
    Leather,
    /// Leather with rows of small holes.
    Perforated,
    /// A striped wood: dark, sharp and close.
    Zebrano,
    /// Flat bundles of fibres, woven; those lying one way catch the light.
    Carbon,
    /// Bricks laid half over half, with mortar between them.
    Brick,
    /// Square tiles with grout between them.
    Tile,
}

/// The words of a look's name that say its pattern, the ones that say most first.
const WORDS: [(&[&str], Pattern); 19] = [
    (&["perforated", "perfurado"], Pattern::Perforated),
    (&["felt", "feltro", "wool", "lã"], Pattern::Felt),
    (&["leather", "couro", "courino", "corino", "courvin"], Pattern::Leather),
    (&["velvet", "veludo", "suede", "camurça"], Pattern::Velvet),
    (&["fabric", "tecido", "linen", "linho", "cotton", "algodão", "canvas", "lona", "nylon", "náilon"], Pattern::Fabric),
    (&["mdf", "mdp"], Pattern::Mdf),
    (&["walnut", "nogueira", "teak", "teca", "imbuia", "wenge"], Pattern::Walnut),
    (&["beech", "faia", "cherry", "cerejeira"], Pattern::Beech),
    (&["birch", "bétula", "betula", "maple", "bordo"], Pattern::Birch),
    (&["pine", "pinus", "pinho"], Pattern::Pine),
    (&["oak", "carvalho", "ash", "freixo", "freijó", "freijo"], Pattern::Oak),
    (&["concrete", "concreto", "cement", "cimento"], Pattern::Concrete),
    (&["granite", "granito", "quartz", "quartzo"], Pattern::Granite),
    (&["marble", "mármore", "marmore"], Pattern::Marble),
    (&["brick", "bricks", "tijolo", "tijolos"], Pattern::Brick),
    (&["tile", "tiles", "azulejo", "azulejos"], Pattern::Tile),
    (&["zebrano", "zebrawood"], Pattern::Zebrano),
    (&["wood", "madeira"], Pattern::Oak),
    (&["fiber", "fibre", "fibra"], Pattern::Carbon),
];

/// From one thread of a cloth to the next, in mm: thick enough to be seen in a photo of a chair.
const THREAD: f32 = 2.5;

/// The size of leather's pebbles, in mm.
const PEBBLE: f32 = 4.0;

/// From one hole of perforated leather to the next, in mm.
const HOLES: f32 = 5.0;

/// The width of one bundle of carbon fibres, in mm.
const BUNDLE: f32 = 4.0;

/// From one brick to the next, along and across the courses, and the mortar between them, in mm.
const BRICK: [f64; 2] = [220.0, 70.0];
const MORTAR: f32 = 10.0;

/// From one tile to the next, in mm.
const TILE: f64 = 150.0;

/// What a wood's grain is made of.
struct Grain {
    /// The width of a year's ring where the board cuts it, mm.
    ring_mm: f32,
    /// How dark a ring's late wood, the fine fibres and the pores are, 0 to 1.
    ring: f32,
    fibre: f32,
    pore: f32,
    /// How much whole bands are lighter or darker.
    band: f32,
    /// How far the rings wander, mm: a flat-sawn board's flames.
    wander: f32,
}

/// A level from 0 to 1 for a lattice point.
fn level(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where the part of a picture that body `name` shows begins, 0 to 1 along and across the grain, so
/// that two doors side by side are not alike: the same place each time the design is opened.
#[must_use]
pub fn start(name: &str) -> [f64; 2] {
    let hash = name.bytes().fold(0x811C_9DC5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    [hash & 0xFFFF, hash >> 16].map(|part| f64::from(part) / 65_536.0)
}

impl Pattern {
    pub const ALL: [Pattern; 18] = [
        Pattern::Oak,
        Pattern::Walnut,
        Pattern::Beech,
        Pattern::Birch,
        Pattern::Pine,
        Pattern::Mdf,
        Pattern::Concrete,
        Pattern::Granite,
        Pattern::Marble,
        Pattern::Fabric,
        Pattern::Velvet,
        Pattern::Felt,
        Pattern::Leather,
        Pattern::Perforated,
        Pattern::Zebrano,
        Pattern::Carbon,
        Pattern::Brick,
        Pattern::Tile,
    ];

    /// The pattern a look of this name has, in English or Portuguese; `None` for a plain one.
    #[must_use]
    pub fn of(look: &str) -> Option<Pattern> {
        let look = look.to_lowercase();
        let words: Vec<&str> = look.split(|c: char| !c.is_alphanumeric()).collect();
        WORDS.iter().find(|(names, _)| names.iter().any(|name| words.contains(name))).map(|(_, pattern)| *pattern)
    }

    /// The word that names it in a look ([`Pattern::of`] finds it again).
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Pattern::Oak => "Oak",
            Pattern::Walnut => "Walnut",
            Pattern::Beech => "Beech",
            Pattern::Birch => "Birch",
            Pattern::Pine => "Pine",
            Pattern::Mdf => "MDF",
            Pattern::Concrete => "Concrete",
            Pattern::Granite => "Granite",
            Pattern::Marble => "Marble",
            Pattern::Fabric => "Fabric",
            Pattern::Velvet => "Velvet",
            Pattern::Felt => "Felt",
            Pattern::Leather => "Leather",
            Pattern::Perforated => "Perforated Leather",
            Pattern::Zebrano => "Zebrano",
            Pattern::Carbon => "Carbon Fiber",
            Pattern::Brick => "Brick",
            Pattern::Tile => "Tile",
        }
    }

    /// How much of a part one copy of the picture covers, along and across the grain, in mm.
    #[must_use]
    pub fn tile_mm(self) -> [f64; 2] {
        match self {
            Pattern::Oak | Pattern::Walnut | Pattern::Beech | Pattern::Birch | Pattern::Pine | Pattern::Zebrano => [1200.0, 400.0],
            Pattern::Mdf | Pattern::Granite => [300.0, 300.0],
            Pattern::Concrete => [800.0, 800.0],
            Pattern::Marble => [1000.0, 1000.0],
            Pattern::Fabric | Pattern::Felt | Pattern::Carbon => [200.0, 200.0],
            Pattern::Velvet => [600.0, 600.0],
            Pattern::Leather | Pattern::Perforated => [320.0, 320.0],
            // It ends in the middle of a course, so that its mirror image goes on with whole bricks.
            Pattern::Brick => [4.0 * BRICK[0], 8.0 * BRICK[1]],
            Pattern::Tile => [4.0 * TILE, 4.0 * TILE],
        }
    }

    /// Smooth noise, -1 to 1, in cells of about `cell` mm along and across the grain; the cells
    /// along are stretched so that a whole number of them goes round the picture.
    fn noise(self, [x, y]: [f32; 2], cell: [f32; 2], seed: u32) -> f32 {
        let tile = self.tile_mm()[0] as f32;
        let round = (tile / cell[0]).round().max(1.0);
        let at = [x * round / tile, y / cell[1]];
        let low = at.map(f32::floor);
        let f = [at[0] - low[0], at[1] - low[1]].map(|f| f * f * (3.0 - 2.0 * f));
        let corner = |dx: i32, dy: i32| level((low[0] as i32 + dx).rem_euclid(round as i32), low[1] as i32 + dy, seed);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        2.0 * mix(mix(corner(0, 0), corner(1, 0), f[0]), mix(corner(0, 1), corner(1, 1), f[0]), f[1]) - 1.0
    }

    /// How near `p`, in mm, is to a crease between two of leather's pebbles, and to a pebble's
    /// middle, 0 to 1 each. A pebble is what lies nearest to one of the points strewn about.
    fn pebbles(self, p: [f32; 2]) -> (f32, f32) {
        let round = (self.tile_mm()[0] as f32 / PEBBLE).round() as i32;
        let at = p.map(|mm| mm / PEBBLE);
        let cell = at.map(|at| at.floor() as i32);
        let (mut nearest, mut next) = (f32::MAX, f32::MAX);
        for x in cell[0] - 1..=cell[0] + 1 {
            for y in cell[1] - 1..=cell[1] + 1 {
                let point = [63, 64].map(|seed| level(x.rem_euclid(round), y, seed));
                let to = [x as f32 + point[0] - at[0], y as f32 + point[1] - at[1]];
                let away = (to[0] * to[0] + to[1] * to[1]).sqrt();
                if away < nearest {
                    (nearest, next) = (away, nearest);
                } else {
                    next = next.min(away);
                }
            }
        }
        (1.0 - smoothstep(0.0, 0.22, next - nearest), 1.0 - smoothstep(0.0, 0.6, nearest))
    }

    /// How dark (above 0) or light (below) the material is at `p`, in mm along and across the
    /// grain.
    fn shade(self, p: [f32; 2]) -> f32 {
        let noise = |p: [f32; 2], cell: [f32; 2], seed: u32| self.noise(p, cell, seed);
        let round = |cell: f32, seed: u32| self.noise(p, [cell; 2], seed);
        let (ring_mm, wander, [ring, fibre, pore, band]) = match self {
            Pattern::Oak => (11.0, 26.0, [0.30, 0.16, 0.42, 0.12]),
            Pattern::Walnut => (15.0, 34.0, [0.42, 0.20, 0.34, 0.24]),
            Pattern::Beech => (9.0, 14.0, [0.10, 0.08, 0.24, 0.06]),
            Pattern::Birch => (18.0, 40.0, [0.12, 0.07, 0.05, 0.09]),
            Pattern::Pine => (24.0, 46.0, [0.34, 0.06, 0.0, 0.08]),
            Pattern::Mdf => return 0.10 * round(3.0, 1) + 0.09 * round(1.2, 2) + 0.05 * round(90.0, 3),
            Pattern::Concrete => {
                // Clouds of cement, sand, and the small holes air leaves on a cast face.
                let hole = smoothstep(0.80, 0.90, round(9.0, 21)) * smoothstep(-0.2, 0.5, round(60.0, 22));
                return 0.10 * round(260.0, 23) + 0.08 * round(80.0, 24) + 0.05 * round(24.0, 25) + 0.06 * round(2.4, 26) + 0.45 * hole;
            }
            Pattern::Granite => {
                let grains = 0.75 * round(3.4, 31) + 0.55 * round(1.5, 32) + 0.25 * round(20.0, 36);
                let dark = smoothstep(0.30, 0.62, grains);
                let light = smoothstep(0.28, 0.62, 0.75 * round(4.2, 33) + 0.55 * round(1.7, 34));
                return 0.55 * dark - 0.38 * light + 0.10 * round(1.1, 35);
            }
            Pattern::Marble => {
                let bend = |cell: f32, by: f32, seed: u32| by * round(cell, seed);
                let bent = [
                    p[0] + bend(210.0, 80.0, 41) + bend(70.0, 24.0, 42) + bend(18.0, 5.0, 49),
                    p[1] + bend(210.0, 80.0, 43) + bend(70.0, 24.0, 44) + bend(18.0, 5.0, 50),
                ];
                // A vein runs where a smooth level crosses nought, along the board and aslant.
                let vein = |cell: [f32; 2], seed: u32, width: f32| {
                    let near = 1.0 - smoothstep(0.0, width, noise(bent, cell, seed).abs());
                    near * near
                };
                let strength = smoothstep(-0.7, 0.6, round(130.0, 45));
                let cloud = 0.12 * smoothstep(0.0, 0.9, round(170.0, 48));
                return 0.62 * strength * vein([420.0, 130.0], 46, 0.10) + 0.30 * vein([210.0, 75.0], 47, 0.10) + cloud;
            }
            Pattern::Fabric => {
                // The picture holds an even number of threads, so its ends meet over and under.
                let threads = p.map(|at| at / THREAD);
                let [across_warp, across_weft] = threads.map(|at| 2.0 * (at - at.floor()) - 1.0).map(|side| side * side);
                let warp_above = (threads[0].floor() + threads[1].floor()).rem_euclid(2.0) < 0.5;
                // The thread above is dark at its two edges and where it dips under the next.
                let (edge, dip, tone) = if warp_above {
                    (across_weft, across_warp, noise(p, [70.0, THREAD], 51))
                } else {
                    (across_warp, across_weft, noise(p, [THREAD, 70.0], 52))
                };
                return 0.42 * edge + 0.20 * dip - 0.22 + 0.13 * tone + 0.05 * round(1.0, 53) + 0.04 * round(60.0, 54);
            }
            Pattern::Velvet => return 0.15 * noise(p, [110.0, 60.0], 55) + 0.10 * noise(p, [36.0, 22.0], 56) + 0.07 * noise(p, [2.2, 1.4], 57),
            Pattern::Felt => {
                // Each fibre bends its own way, or it would look woven.
                let bent = [p[0] + 5.0 * round(9.0, 71) + 1.5 * round(3.0, 72), p[1] + 5.0 * round(9.0, 73) + 1.5 * round(3.0, 74)];
                let fibres = noise(bent, [6.0, 0.9], 75) + noise(bent, [0.9, 6.0], 76);
                return 0.13 * fibres + 0.12 * round(1.0, 77) + 0.05 * round(14.0, 78);
            }
            Pattern::Perforated => {
                // A whole number of holes goes round the picture, so the rows run on.
                let from_middle = p.map(|at| (at / HOLES - (at / HOLES).floor() - 0.5) * HOLES);
                let away = (from_middle[0] * from_middle[0] + from_middle[1] * from_middle[1]).sqrt();
                return 0.85 * (1.0 - smoothstep(0.7, 1.1, away)) + 0.04 * round(1.4, 79) + 0.05 * round(90.0, 66) - 0.04;
            }
            Pattern::Zebrano => {
                let wander = 14.0 * noise(p, [600.0, 90.0], 4) + 3.0 * noise(p, [200.0, 30.0], 5) + 0.6 * noise(p, [60.0, 4.0], 6);
                let stripe = (p[1] + wander) / 13.0 + noise([p[0], p[1] + wander], [1200.0, 34.0], 7);
                let at = stripe - stripe.floor();
                let dark = smoothstep(0.38, 0.62, at) * (1.0 - smoothstep(0.88, 1.0, at));
                let strength = 0.7 + 0.3 * noise(p, [500.0, 24.0], 8);
                let fibre = noise(p, [70.0, 0.9], 9) + 0.6 * noise(p, [28.0, 0.5], 10);
                return 0.95 * strength * (dark - 0.30) + 0.10 * fibre + 0.08 * noise(p, [900.0, 55.0], 12);
            }
            Pattern::Carbon => {
                let bundles = p.map(|at| at / BUNDLE);
                let [across_warp, across_weft] = bundles.map(|at| 2.0 * (at - at.floor()) - 1.0).map(|side| side * side);
                let warp_above = (bundles[0].floor() + bundles[1].floor()).rem_euclid(2.0) < 0.5;
                let (lit, edge, dip, fibres) = if warp_above {
                    (-0.42, across_weft, across_warp, noise(p, [30.0, 0.7], 81))
                } else {
                    (0.22, across_warp, across_weft, noise(p, [0.7, 30.0], 82))
                };
                return lit + 0.30 * edge * edge + 0.22 * dip + 0.10 * fibres;
            }
            Pattern::Brick => {
                let [length, height] = BRICK.map(|mm| mm as f32);
                let course = (p[1] / height + 0.5).floor();
                let along = p[0] / length + 0.5 * course.rem_euclid(2.0);
                let x = (along - along.floor() - 0.5) * length;
                let y = p[1] - course * height;
                // How far inside the brick's edge, which is not quite straight.
                let half = [length, height].map(|mm| 0.5 * (mm - MORTAR));
                let inside = (half[0] - x.abs()).min(half[1] - y.abs()) + 1.6 * round(14.0, 83) + 0.8 * round(4.0, 84);
                let mortar = 1.0 - smoothstep(-1.0, 1.5, inside);
                let baked = 0.30 * level((along.floor() as i32).rem_euclid(4), course as i32, 85);
                let face =
                    baked + 0.12 * round(40.0, 86) + 0.10 * round(5.0, 87) + 0.05 * round(2.2, 88) + 0.25 * (1.0 - smoothstep(0.0, 5.0, inside));
                return face * (1.0 - mortar) + mortar * (0.10 * round(5.0, 89) - 0.78);
            }
            Pattern::Tile => {
                let tiles = p.map(|at| at / TILE as f32);
                let sides = tiles.map(|at| at - at.floor()).map(|at| at.min(1.0 - at) * TILE as f32);
                let inside = sides[0].min(sides[1]);
                let grout = 1.0 - smoothstep(1.2, 2.4, inside);
                let [column, row] = tiles.map(|at| at.floor() as i32);
                let face = 0.05 * level(column.rem_euclid(4), row, 91) - 0.02 + 0.10 * (1.0 - smoothstep(2.4, 6.0, inside));
                return 0.72 * grout + (1.0 - grout) * face;
            }
            Pattern::Leather => {
                let (crease, inside) = self.pebbles([p[0] + 1.2 * round(9.0, 61), p[1] + 1.2 * round(9.0, 62)]);
                return 0.50 * crease * (0.75 + 0.25 * round(40.0, 65)) - 0.16 * inside + 0.07 * round(90.0, 66) - 0.02;
            }
        };
        let g = Grain { ring_mm, ring, fibre, pore, band, wander };
        let wander = g.wander * noise(p, [600.0, 90.0], 4) + 0.22 * g.wander * noise(p, [200.0, 30.0], 5) + 0.6 * noise(p, [60.0, 4.0], 6);
        // Rings are not all as wide: the places they lie at are pushed about.
        let ring = (p[1] + wander) / g.ring_mm + 0.8 * noise([p[0], p[1] + wander], [1200.0, 2.7 * g.ring_mm], 7);
        let year = ring - ring.floor();
        // A ring darkens slowly through the summer and ends sharply.
        let late = smoothstep(0.25, 0.88, year) * (1.0 - smoothstep(0.93, 1.0, year));
        let strength = 0.65 + 0.35 * noise(p, [500.0, 24.0], 8);
        let fibre = noise(p, [70.0, 0.9], 9) + 0.6 * noise(p, [28.0, 0.5], 10);
        // Pores: short dark dashes, thickest where a ring begins.
        let pore = smoothstep(0.42, 0.78, noise(p, [16.0, 0.8], 11)) * (0.35 + 0.65 * (1.0 - smoothstep(0.0, 0.45, year)));
        g.ring * strength * (late - 0.35) + g.fibre * fibre + g.pore * pore + g.band * noise(p, [900.0, 55.0], 12)
    }

    /// The picture: how dark (above 0) or light each place of [`SIZE`] is, in 127ths. Baked the
    /// first time it is asked for and kept, half a megabyte each.
    #[must_use]
    pub fn picture(self) -> &'static [i8] {
        static BAKED: [OnceLock<Vec<i8>>; Pattern::ALL.len()] = [const { OnceLock::new() }; Pattern::ALL.len()];
        // Every pattern has its place: the empty slice is never seen.
        BAKED.get(self as usize).map_or(&[], |baked| baked.get_or_init(|| self.bake()))
    }

    fn bake(self) -> Vec<i8> {
        let [w, h] = SIZE;
        let [along, across] = self.tile_mm().map(|mm| mm as f32);
        let mut shades = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let p = [(x as f32 + 0.5) / w as f32 * along, (y as f32 + 0.5) / h as f32 * across];
                shades.push((self.shade(p).clamp(-0.85, 0.85) * 127.0).round() as i8);
            }
        }
        shades
    }

    /// The colours its darks and lights are drawn in on a part of colour `look`.
    fn inks(self, look: [u8; 3]) -> [[u8; 3]; 2] {
        let [red, green, blue] = look.map(f32::from);
        // The darks of a wood or a stone are warmer than it: its blue goes first.
        let soft = matches!(self, Pattern::Fabric | Pattern::Velvet | Pattern::Felt | Pattern::Leather | Pattern::Perforated);
        let warm = if soft { [0.42, 0.40, 0.38] } else { [0.42, 0.37, 0.32] };
        let dark = [red * warm[0], green * warm[1], blue * warm[2]].map(|c| c as u8);
        // The lights keep its hue, and a dark look's are not washed out.
        let light = [red, green, blue].map(|c| (c * 1.45 + 14.0).min(255.0) as u8);
        // Mortar and grout keep their own grey, whatever the colour of what they hold.
        match self {
            Pattern::Brick => return [dark, [196, 190, 180]],
            Pattern::Tile => return [[150, 148, 144], light],
            _ => {}
        }
        let stone = matches!(self, Pattern::Granite | Pattern::Marble);
        if stone && red + green + blue < 270.0 {
            // A dark stone is veined and flecked in white.
            let white = [red, green, blue].map(|c| (c + 0.62 * (240.0 - c)) as u8);
            return if self == Pattern::Marble { [white, light] } else { [dark, white] };
        }
        [dark, light]
    }

    /// Its [`Pattern::picture`] for a part of colour `look`, to lay over it: straight
    /// RGBA8, see-through where the part shows its own colour.
    #[must_use]
    pub fn overlay(self, look: [u8; 3]) -> Vec<u8> {
        let [dark, light] = self.inks(look);
        self.picture()
            .iter()
            .flat_map(|shade| {
                let [r, g, b] = if *shade > 0 { dark } else { light };
                [r, g, b, (u16::from(shade.unsigned_abs()) * 255 / 127).min(255) as u8]
            })
            .collect()
    }

    /// The picture for a photo, RGB8 of [`SIZE`]: in full colour, and with its mirror image across
    /// the grain below it, so that it only has to repeat. It covers [`Pattern::photo_tile_mm`].
    #[must_use]
    pub fn photo(self, look: [u8; 3]) -> Vec<u8> {
        let [dark, light] = self.inks(look);
        let row = SIZE[0] as usize;
        let (rows, _) = self.picture().as_chunks::<{ 2 * SIZE[0] as usize }>();
        rows.iter()
            .chain(rows.iter().rev())
            .flat_map(|two| (0..row).map(move |x| [x, x + row].map(|at| two.get(at).copied().unwrap_or_default())))
            .flat_map(|[a, b]| {
                // Few enough shades that the file stays small, too close to be told apart, and
                // stronger than on the screen: a photo's light and its cleaning soften them.
                let shade = ((i16::from(a) + i16::from(b)) * PHOTO_STRENGTH / 80 * 4).clamp(-108, 108);
                let ink = if shade > 0 { dark } else { light };
                let a = f32::from(shade.unsigned_abs()) / 127.0;
                [0, 1, 2].map(|k| (f32::from(look[k]) * (1.0 - a) + f32::from(ink[k]) * a).round().clamp(0.0, 255.0) as u8)
            })
            .collect()
    }

    /// How much of a part [`Pattern::photo`] covers, along and across the grain, in mm.
    #[must_use]
    pub fn photo_tile_mm(self) -> [f64; 2] {
        let [along, across] = self.tile_mm();
        [along, 2.0 * across]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_s_name_says_its_pattern() {
        for (name, pattern) in [
            ("Oak", Some(Pattern::Oak)),
            ("Wood - Dark Walnut", Some(Pattern::Walnut)),
            ("Nogueira escura", Some(Pattern::Walnut)),
            ("MDF", Some(Pattern::Mdf)),
            ("Madeira do cliente", Some(Pattern::Oak)),
            ("Stone - White Marble", Some(Pattern::Marble)),
            ("Mármore preto", Some(Pattern::Marble)),
            ("Concreto", Some(Pattern::Concrete)),
            ("Leather - Black", Some(Pattern::Leather)),
            ("Couro caramelo", Some(Pattern::Leather)),
            ("Couro perfurado", Some(Pattern::Perforated)),
            ("Feltro cinza", Some(Pattern::Felt)),
            ("Tijolo vermelho", Some(Pattern::Brick)),
            ("Azulejo branco", Some(Pattern::Tile)),
            ("Fibra de carbono", Some(Pattern::Carbon)),
            ("Madeira - Zebrano", Some(Pattern::Zebrano)),
            ("Steel - Carbon", None),
            ("Satin - Champagne", None),
            ("Vinyl - Black", None),
            ("Veludo verde", Some(Pattern::Velvet)),
            ("Fabric - Natural Linen", Some(Pattern::Fabric)),
            ("Tecido da cadeira", Some(Pattern::Fabric)),
            ("Paint - Red", None),
            ("Soaked Ashtray", None),
            ("", None),
        ] {
            assert_eq!(Pattern::of(name), pattern, "{name}");
        }
        for pattern in Pattern::ALL {
            assert_eq!(Pattern::of(pattern.word()), Some(pattern));
        }
    }

    #[test]
    fn a_picture_meets_itself_along_the_grain() {
        for pattern in Pattern::ALL {
            let [along, across] = pattern.tile_mm().map(|mm| mm as f32);
            for y in 0..100 {
                let y = y as f32 / 100.0 * across;
                let [start, end] = [0.0, along].map(|x| pattern.shade([x, y]));
                assert!((start - end).abs() < 2e-2, "{pattern:?} at {y}: {start} {end}");
            }
        }
    }

    #[test]
    fn a_wood_changes_faster_across_the_grain_than_along() {
        for wood in [Pattern::Oak, Pattern::Walnut, Pattern::Beech, Pattern::Birch, Pattern::Pine, Pattern::Zebrano] {
            let change = |step: [f32; 2]| {
                let at = |i: usize| [(i % 40) as f32 * 29.0, (i / 40) as f32 * 9.0];
                (0..1600).map(|i| (wood.shade(at(i)) - wood.shade([at(i)[0] + step[0], at(i)[1] + step[1]])).abs()).sum::<f32>()
            };
            assert!(change([0.0, 3.0]) > 1.5 * change([3.0, 0.0]), "{wood:?}");
        }
    }

    #[test]
    fn a_pattern_leaves_most_of_the_look_s_colour() {
        for pattern in Pattern::ALL {
            let shades = pattern.picture();
            assert_eq!(shades.len(), (SIZE[0] * SIZE[1]) as usize);
            let mean = shades.iter().map(|s| f64::from(s.unsigned_abs())).sum::<f64>() / shades.len() as f64 / 127.0;
            assert!(mean > 0.01 && mean < 0.4, "{pattern:?}: {mean}");
            let look = [190, 146, 92];
            assert_eq!(pattern.overlay(look).len(), shades.len() * 4);
            let full = pattern.photo(look);
            assert_eq!(full.len(), shades.len() * 3);
            let row = 3 * SIZE[0] as usize;
            assert_eq!(full[..row], full[full.len() - row..], "its two halves mirror each other");
            let average = |k: usize| full.iter().skip(k).step_by(3).map(|c| f64::from(*c)).sum::<f64>() / shades.len() as f64;
            assert!((0..3).all(|k| (average(k) - f64::from(look[k])).abs() < 45.0), "{pattern:?}");
        }
    }
}
