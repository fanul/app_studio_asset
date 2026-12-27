//! Rules for a [`Model`]: the 3D shape recipe of anything that is not a character.
//!
//! A model is data, written by a person, the prop catalogue or a language model, so it
//! is checked like any other input: known shapes, sane sizes, colours that exist.

use crate::manifest::{Dimensions, Model, Piece};

pub const SHAPES: [&str; 6] = ["ball", "box", "cylinder", "cone", "capsule", "torus"];
pub const MAX_PIECES: usize = 64;
pub const MAX_PALETTE: usize = 8;
/// Largest size or offset of a piece, in units (a character is two units tall).
pub const MAX_EXTENT: f64 = 20.0;
/// One model unit in metres: a two-unit figure stands 1.7 m tall.
pub const UNIT_METRES: f64 = 0.85;

/// A rule the model breaks. `code` doubles as the localization key (`issue.<code>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelIssue {
    pub code: &'static str,
    pub field: String,
    pub detail: String,
}

fn piece_issue(piece: &Piece, palette: usize) -> Option<(&'static str, String)> {
    if !SHAPES.contains(&piece.shape.as_str()) {
        return Some(("model_shape_unknown", piece.shape.clone()));
    }
    let finite = |values: &[f64; 3]| values.iter().all(|value| value.is_finite());
    if !finite(&piece.size) || piece.size.iter().any(|v| *v <= 0.0 || *v > MAX_EXTENT) {
        return Some(("model_size_invalid", format!("{:?}", piece.size)));
    }
    if !finite(&piece.at) || piece.at.iter().any(|v| v.abs() > MAX_EXTENT) {
        return Some(("model_position_invalid", format!("{:?}", piece.at)));
    }
    if !finite(&piece.turn) || piece.turn.iter().any(|v| v.abs() > 360.0) {
        return Some(("model_turn_invalid", format!("{:?}", piece.turn)));
    }
    if !piece.round.is_finite() || piece.round < 0.0 || piece.round > MAX_EXTENT {
        return Some(("model_size_invalid", piece.round.to_string()));
    }
    if piece.color >= palette {
        return Some(("model_color_missing", piece.color.to_string()));
    }
    None
}

pub fn issues(model: &Model) -> Vec<ModelIssue> {
    let mut found = Vec::new();
    let mut report = |code: &'static str, field: String, detail: String| {
        found.push(ModelIssue {
            code,
            field,
            detail,
        });
    };
    if model.pieces.is_empty() {
        report("model_empty", "model.pieces".into(), String::new());
    }
    if model.pieces.len() > MAX_PIECES {
        let count = model.pieces.len().to_string();
        report("model_too_large", "model.pieces".into(), count);
    }
    if model.palette.is_empty() || model.palette.len() > MAX_PALETTE {
        let count = model.palette.len().to_string();
        report("model_palette_invalid", "model.palette".into(), count);
    }
    for color in &model.palette {
        if !crate::wardrobe::is_hex_color(color) {
            report("model_color_invalid", "model.palette".into(), color.clone());
        }
    }
    for (index, piece) in model.pieces.iter().take(MAX_PIECES).enumerate() {
        if let Some((code, detail)) = piece_issue(piece, model.palette.len()) {
            report(code, format!("model.pieces.{index}"), detail);
        }
    }
    found
}

/// Canonical form: upper-case colours, lower-case shape names.
pub fn normalize(model: &mut Model) {
    for color in &mut model.palette {
        *color = color.trim().to_uppercase();
    }
    for piece in &mut model.pieces {
        piece.shape = piece.shape.trim().to_lowercase();
    }
}

/// The box the model fills, as (min, max) corners. Turns are ignored: a piece counts
/// with its unturned box, which is close enough for sizing and framing.
pub fn extent(model: &Model) -> Option<([f64; 3], [f64; 3])> {
    let mut pieces = model.pieces.iter();
    let first = pieces.next()?;
    let corners = |piece: &Piece| {
        let mut low = [0.0; 3];
        let mut high = [0.0; 3];
        for axis in 0..3 {
            low[axis] = piece.at[axis] - piece.size[axis] / 2.0;
            high[axis] = piece.at[axis] + piece.size[axis] / 2.0;
        }
        (low, high)
    };
    let (mut low, mut high) = corners(first);
    for piece in pieces {
        let (piece_low, piece_high) = corners(piece);
        for axis in 0..3 {
            low[axis] = low[axis].min(piece_low[axis]);
            high[axis] = high[axis].max(piece_high[axis]);
        }
    }
    Some((low, high))
}

/// Real-world size of the model in metres, rounded to centimetres.
pub fn dimensions(model: &Model) -> Option<Dimensions> {
    let (low, high) = extent(model)?;
    let metres = |axis: usize| ((high[axis] - low[axis]) * UNIT_METRES * 100.0).round() / 100.0;
    Some(Dimensions {
        width: metres(0),
        height: metres(1),
        depth: metres(2),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(shape: &str, size: [f64; 3], at: [f64; 3], color: usize) -> Piece {
        Piece {
            shape: shape.to_string(),
            size,
            at,
            color,
            ..Piece::default()
        }
    }

    #[test]
    fn a_sound_model_passes_and_reports_its_size() {
        let model = Model {
            palette: vec!["#8C4A2B".into(), "#E7C36A".into()],
            pieces: vec![
                piece("box", [0.6, 0.4, 0.2], [0.0, 0.2, 0.0], 0),
                piece("torus", [0.3, 0.3, 0.04], [0.0, 0.45, 0.0], 1),
            ],
        };
        assert_eq!(issues(&model), []);
        let size = dimensions(&model).unwrap();
        assert_eq!((size.width, size.height, size.depth), (0.51, 0.51, 0.17));
    }

    #[test]
    fn broken_models_are_reported_piece_by_piece() {
        let mut model = Model {
            palette: vec!["red".into()],
            pieces: vec![
                piece("pyramid", [1.0, 1.0, 1.0], [0.0; 3], 0),
                piece("ball", [0.0, 1.0, 1.0], [0.0; 3], 0),
                piece("ball", [1.0, 1.0, 1.0], [0.0, 99.0, 0.0], 0),
                piece("ball", [1.0, 1.0, 1.0], [0.0; 3], 3),
                piece("BOX ", [1.0, f64::NAN, 1.0], [0.0; 3], 0),
            ],
        };
        normalize(&mut model);
        assert_eq!(model.pieces[4].shape, "box");
        let codes: Vec<&str> = issues(&model).iter().map(|issue| issue.code).collect();
        assert_eq!(
            codes,
            [
                "model_color_invalid",
                "model_shape_unknown",
                "model_size_invalid",
                "model_position_invalid",
                "model_color_missing",
                "model_size_invalid"
            ]
        );
        assert_eq!(issues(&Model::default())[0].code, "model_empty");
        assert!(extent(&Model::default()).is_none());
    }
}
