//! The cutting plan of rectangular pieces on stock sheets (MDF, plywood), as a panel saw cuts
//! them: every cut runs from edge to edge of what is left, and takes the blade's width away.
//! Pieces lie flat with their length along the sheet's length, which keeps the grain, unless the
//! sheet has none and they may turn.

use crate::{Refused, Result};

const OPERATION: &str = "cutting plan";

/// The most pieces one plan takes.
pub const MAX_PIECES: usize = 2000;

/// The largest sheet or piece side, in mm.
pub const MAX_SIDE: f64 = 100_000.0;

/// How much larger than the room left a piece may measure and still fit, in mm.
const FIT: f64 = 1e-6;

/// The sheets pieces are cut from, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stock {
    pub length: f64,
    pub width: f64,
    /// The width of a cut.
    pub kerf: f64,
    /// What is taken off each side of a new sheet.
    pub trim: f64,
    /// The pieces may be turned a quarter turn: the sheet has no grain.
    pub turn: bool,
}

/// A piece to cut, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub length: f64,
    pub width: f64,
}

/// Where a piece lies on its sheet: its corner nearest the sheet's, and its sides along the
/// sheet's length and width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The piece's place in the list given to [`plan`].
    pub piece: usize,
    pub x: f64,
    pub y: f64,
    pub length: f64,
    pub width: f64,
    pub turned: bool,
}

/// The sheets to cut, and the pieces no sheet can hold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub sheets: Vec<Vec<Placed>>,
    pub too_large: Vec<usize>,
}

/// A rectangle of a sheet not cut yet.
#[derive(Clone, Copy, Debug)]
struct Free {
    x: f64,
    y: f64,
    length: f64,
    width: f64,
}

/// Which pieces are laid first.
#[derive(Clone, Copy)]
enum Order {
    Area,
    LongSide,
    Length,
    Width,
}

impl Order {
    const ALL: [Self; 4] = [Self::Area, Self::LongSide, Self::Length, Self::Width];

    fn key(self, piece: Piece) -> (f64, f64) {
        let (area, long) = (piece.length * piece.width, piece.length.max(piece.width));
        match self {
            Self::Area => (area, long),
            Self::LongSide => (long, area),
            Self::Length => (piece.length, piece.width),
            Self::Width => (piece.width, piece.length),
        }
    }
}

/// Which way the first cut beside a laid piece runs.
#[derive(Clone, Copy)]
enum FirstCut {
    /// Along the sheet's length.
    Along,
    /// Across it.
    Across,
    /// Whichever leaves the larger rectangle whole.
    KeepLargest,
}

impl FirstCut {
    const ALL: [Self; 3] = [Self::KeepLargest, Self::Along, Self::Across];
}

/// Lay `pieces` on as few sheets of `stock` as the ways tried need; of plans with as many sheets,
/// the one that leaves the last sheet emptiest.
pub fn plan(stock: &Stock, pieces: &[Piece]) -> Result<Plan> {
    let side = |v: f64| v.is_finite() && v > 0.0 && v <= MAX_SIDE;
    if !side(stock.length) || !side(stock.width) {
        return Err(Refused::invalid(OPERATION, "a sheet's sides are above 0 and at most 100 m"));
    }
    if !(stock.kerf.is_finite() && stock.trim.is_finite() && stock.kerf >= 0.0 && stock.trim >= 0.0) {
        return Err(Refused::invalid(OPERATION, "the cut's width and the trim are 0 or more"));
    }
    let whole = Free { x: stock.trim, y: stock.trim, length: stock.length - 2.0 * stock.trim, width: stock.width - 2.0 * stock.trim };
    if whole.length <= 0.0 || whole.width <= 0.0 {
        return Err(Refused::invalid(OPERATION, "the trim leaves nothing of the sheet"));
    }
    if pieces.len() > MAX_PIECES {
        return Err(Refused::argument(OPERATION));
    }
    if pieces.iter().any(|p| !side(p.length) || !side(p.width)) {
        return Err(Refused::invalid(OPERATION, "a piece's sides are above 0 and at most 100 m"));
    }
    let (fits, too_large): (Vec<usize>, Vec<usize>) =
        (0..pieces.len()).partition(|&i| pieces.get(i).is_some_and(|p| place(&whole, *p, stock.turn).is_some()));
    let mut best: Option<(Vec<Vec<Placed>>, f64)> = None;
    for order in Order::ALL {
        let mut sorted: Vec<(usize, Piece)> = fits.iter().filter_map(|&i| Some((i, *pieces.get(i)?))).collect();
        sorted.sort_by(|a, b| {
            let (a_key, b_key) = (order.key(a.1), order.key(b.1));
            b_key.0.total_cmp(&a_key.0).then(b_key.1.total_cmp(&a_key.1)).then(a.0.cmp(&b.0))
        });
        for first_cut in FirstCut::ALL {
            let sheets = lay(&whole, stock, &sorted, first_cut);
            let last = sheets.last().map_or(0.0, |sheet| sheet.iter().map(|p| p.length * p.width).sum());
            if best.as_ref().is_none_or(|(kept, filled)| (sheets.len(), last) < (kept.len(), *filled)) {
                best = Some((sheets, last));
            }
        }
    }
    Ok(Plan { sheets: best.map(|(sheets, _)| sheets).unwrap_or_default(), too_large })
}

/// How `piece` lies in `free`, turned or not, and the narrower strip it leaves; `None` when it
/// does not fit.
fn place(free: &Free, piece: Piece, turn: bool) -> Option<(Piece, bool, f64)> {
    let strip = |p: Piece| {
        let (length, width) = (free.length - p.length, free.width - p.width);
        (length >= -FIT && width >= -FIT).then(|| length.min(width))
    };
    let turned = Piece { length: piece.width, width: piece.length };
    let straight = strip(piece).map(|left| (piece, false, left));
    let turned = if turn { strip(turned).map(|left| (turned, true, left)) } else { None };
    match (straight, turned) {
        (Some(a), Some(b)) => Some(if b.2 < a.2 { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// Lay the pieces in the order given, each on the first sheet with room for it.
fn lay(whole: &Free, stock: &Stock, pieces: &[(usize, Piece)], first_cut: FirstCut) -> Vec<Vec<Placed>> {
    let mut sheets: Vec<(Vec<Placed>, Vec<Free>)> = Vec::new();
    for &(index, piece) in pieces {
        let tightest = |left: &[Free]| {
            left.iter()
                .enumerate()
                .filter_map(|(at, free)| place(free, piece, stock.turn).map(|(laid, turned, strip)| (at, laid, turned, strip)))
                .min_by(|a, b| a.3.total_cmp(&b.3))
        };
        let mut found = sheets.iter().enumerate().find_map(|(sheet, (_, left))| tightest(left).map(|hit| (sheet, hit)));
        if found.is_none() {
            sheets.push((Vec::new(), vec![*whole]));
            found = sheets.last().and_then(|(_, left)| tightest(left)).map(|hit| (sheets.len() - 1, hit));
        }
        let Some((sheet, (at, laid, turned, _))) = found else { continue };
        let Some((placed, left)) = sheets.get_mut(sheet) else { continue };
        let free = left.swap_remove(at);
        placed.push(Placed { piece: index, x: free.x, y: free.y, length: laid.length, width: laid.width, turned });
        left.extend(cut(&free, laid, stock.kerf, first_cut));
    }
    sheets.into_iter().map(|(placed, _)| placed).collect()
}

/// What is left of `free` once `laid` is cut from its corner.
fn cut(free: &Free, laid: Piece, kerf: f64, first_cut: FirstCut) -> impl Iterator<Item = Free> {
    let (beside, above) = (free.length - laid.length - kerf, free.width - laid.width - kerf);
    let along = match first_cut {
        FirstCut::Along => true,
        FirstCut::Across => false,
        FirstCut::KeepLargest => free.length * above >= beside * free.width,
    };
    let (x, y) = (free.x + laid.length + kerf, free.y + laid.width + kerf);
    let (right, top) = if along {
        (Free { x, y: free.y, length: beside, width: laid.width }, Free { x: free.x, y, length: free.length, width: above })
    } else {
        (Free { x, y: free.y, length: beside, width: free.width }, Free { x: free.x, y, length: laid.length, width: above })
    };
    [right, top].into_iter().filter(|f| f.length > FIT && f.width > FIT)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const SHEET: Stock = Stock { length: 2750.0, width: 1850.0, kerf: 4.0, trim: 10.0, turn: false };

    fn piece(length: f64, width: f64) -> Piece {
        Piece { length, width }
    }

    /// Every piece is on a sheet once, inside the trimmed sheet, and a cut away from the others.
    fn check(stock: &Stock, pieces: &[Piece], plan: &Plan) {
        let mut seen: Vec<usize> = plan.sheets.iter().flatten().map(|p| p.piece).chain(plan.too_large.iter().copied()).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..pieces.len()).collect::<Vec<_>>());
        for sheet in &plan.sheets {
            for (i, a) in sheet.iter().enumerate() {
                let sides = (pieces[a.piece].length, pieces[a.piece].width);
                assert_eq!((a.length, a.width), if a.turned { (sides.1, sides.0) } else { sides });
                assert!(stock.turn || !a.turned);
                assert!(a.x >= stock.trim && a.y >= stock.trim);
                assert!(a.x + a.length <= stock.length - stock.trim + 1e-3 && a.y + a.width <= stock.width - stock.trim + 1e-3);
                for b in &sheet[i + 1..] {
                    let apart = |a0: f64, a1: f64, b0: f64, b1: f64| a1 + stock.kerf <= b0 + 1e-3 || b1 + stock.kerf <= a0 + 1e-3;
                    assert!(apart(a.x, a.x + a.length, b.x, b.x + b.length) || apart(a.y, a.y + a.width, b.y, b.y + b.width), "{a:?} meets {b:?}");
                }
            }
        }
    }

    #[test]
    fn pieces_fill_a_sheet_with_the_cuts_between_them() {
        // 2730 x 1830 are left after the trim: three rows of 607 with two 4 mm cuts take 1829.
        let pieces = vec![piece(2730.0, 607.0); 3];
        let one = plan(&SHEET, &pieces).unwrap();
        check(&SHEET, &pieces, &one);
        assert_eq!(one.sheets.len(), 1);
        // A millimetre wider, the cuts no longer fit.
        let pieces = vec![piece(2730.0, 608.0); 3];
        let two = plan(&SHEET, &pieces).unwrap();
        check(&SHEET, &pieces, &two);
        assert_eq!(two.sheets.len(), 2);
    }

    #[test]
    fn a_piece_turns_only_on_a_sheet_without_grain() {
        let pieces = [piece(1000.0, 2000.0)];
        assert_eq!(plan(&SHEET, &pieces).unwrap().too_large, [0]);
        let plain = Stock { turn: true, ..SHEET };
        let laid = plan(&plain, &pieces).unwrap();
        check(&plain, &pieces, &laid);
        assert!(laid.too_large.is_empty() && laid.sheets[0][0].turned);
    }

    #[test]
    fn mixed_pieces_never_overlap() {
        let pieces: Vec<Piece> = (0..120).map(|i| piece(200.0 + f64::from(i * 37 % 900), 80.0 + f64::from(i * 53 % 500))).collect();
        for turn in [false, true] {
            let stock = Stock { turn, ..SHEET };
            let laid = plan(&stock, &pieces).unwrap();
            check(&stock, &pieces, &laid);
            let area: f64 = pieces.iter().map(|p| p.length * p.width).sum();
            let least = area / (2730.0 * 1830.0);
            assert!((laid.sheets.len() as f64) < least * 1.35 + 1.0, "{} sheets for {least}", laid.sheets.len());
        }
    }

    #[test]
    fn what_cannot_be_cut_is_refused() {
        assert!(plan(&Stock { length: f64::NAN, ..SHEET }, &[]).is_err());
        assert!(plan(&Stock { trim: 925.0, ..SHEET }, &[]).is_err());
        assert!(plan(&Stock { kerf: -1.0, ..SHEET }, &[]).is_err());
        assert!(plan(&SHEET, &[piece(0.0, 10.0)]).is_err());
        assert!(plan(&SHEET, &vec![piece(10.0, 10.0); MAX_PIECES + 1]).is_err());
        assert_eq!(plan(&SHEET, &[]).unwrap(), Plan::default());
    }
}
