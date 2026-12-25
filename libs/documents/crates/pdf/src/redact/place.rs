use lopdf::{Object, content::Operation};

use crate::read::number_of;

const NARROWEST_LETTER: f64 = 0.25;

const WIDEST_LETTER: f64 = 1.1;

pub(super) type Matrix = [f64; 6];

pub(super) fn multiply(left: Matrix, right: Matrix) -> Matrix {
    [
        left[1].mul_add(right[2], left[0] * right[0]),
        left[1].mul_add(right[3], left[0] * right[1]),
        left[3].mul_add(right[2], left[2] * right[0]),
        left[3].mul_add(right[3], left[2] * right[1]),
        left[5].mul_add(right[2], left[4] * right[0]) + right[4],
        left[5].mul_add(right[3], left[4] * right[1]) + right[5],
    ]
}

pub(super) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn matrix_of(operands: &[Object]) -> Option<Matrix> {
    let numbers: Vec<f64> = operands.iter().map(number_of).collect::<Option<_>>()?;
    <[f64; 6]>::try_from(numbers).ok()
}

fn apply(matrix: Matrix, x: f64, y: f64) -> (f64, f64) {
    (
        matrix[2].mul_add(y, matrix[0] * x) + matrix[4],
        matrix[3].mul_add(y, matrix[1] * x) + matrix[5],
    )
}

pub(super) fn hits(bounds: [f64; 4], rects: &[[f64; 4]]) -> bool {
    rects.iter().any(|rect| {
        bounds[0] < rect[2] && bounds[2] > rect[0] && bounds[1] < rect[3] && bounds[3] > rect[1]
    })
}

pub(super) fn box_of(points: &[(f64, f64)]) -> [f64; 4] {
    let xs = points.iter().map(|point| point.0);
    let ys = points.iter().map(|point| point.1);
    [
        xs.clone().fold(f64::INFINITY, f64::min),
        ys.clone().fold(f64::INFINITY, f64::min),
        xs.fold(f64::NEG_INFINITY, f64::max),
        ys.fold(f64::NEG_INFINITY, f64::max),
    ]
}

pub(super) fn landing([left, bottom, right, top]: [f64; 4], matrix: Matrix) -> [f64; 4] {
    box_of(&[
        apply(matrix, left, bottom),
        apply(matrix, right, bottom),
        apply(matrix, left, top),
        apply(matrix, right, top),
    ])
}

/// What `q` saves and `Q` restores.
#[derive(Clone, Copy)]
pub(super) struct Graphics {
    pub(super) matrix: Matrix,
    pub(super) font_size: f64,
    pub(super) leading: f64,
    pub(super) char_space: f64,
    pub(super) word_space: f64,
    pub(super) h_scale: f64,
    pub(super) rise: f64,
}

pub(super) struct State {
    pub(super) now: Graphics,
    pub(super) stack: Vec<Graphics>,
    text: Matrix,
    line: Matrix,
    x_min: f64,
    x_max: f64,
}

impl State {
    pub(super) fn new(now: Graphics) -> Self {
        Self {
            now,
            stack: Vec::new(),
            text: IDENTITY,
            line: IDENTITY,
            x_min: 0.0,
            x_max: 0.0,
        }
    }

    fn move_line(&mut self, x: f64, y: f64) {
        self.line = multiply([1.0, 0.0, 0.0, 1.0, x, y], self.line);
        self.text = self.line;
        self.x_min = 0.0;
        self.x_max = 0.0;
    }

    fn take_text_bytes(&mut self, bytes: &[u8], size: f64, span_min: &mut f64, span_max: &mut f64) {
        let Graphics {
            char_space,
            word_space,
            h_scale,
            ..
        } = self.now;
        let count = bytes.len() as f64;
        let spaces = bytes.iter().filter(|&&b| b == b' ').count() as f64;
        let width =
            |letter: f64| (count * (size * letter + char_space) + spaces * word_space) * h_scale;
        let (low, high) = (width(NARROWEST_LETTER), width(WIDEST_LETTER));
        let (step_min, step_max) = if low <= high {
            (low, high)
        } else {
            (high, low)
        };
        let start = self.x_min.min(self.x_max);
        let end = self.x_max.max(self.x_min);
        *span_min = span_min.min(start).min(start + step_min);
        *span_max = span_max.max(end).max(end + step_max);
        self.x_min += step_min;
        self.x_max += step_max;
    }

    fn advance_text(&mut self, operation: &Operation) -> [f64; 4] {
        let size = self.now.font_size.abs().max(1.0);
        let (scale, rise) = (self.now.h_scale, self.now.rise);
        let mut span_min = f64::INFINITY;
        let mut span_max = f64::NEG_INFINITY;

        let items: &[Object] = match operation.operator.as_str() {
            "\"" => operation.operands.get(2..3).unwrap_or_default(),
            _ => &operation.operands,
        };
        for operand in items {
            match operand {
                Object::String(bytes, _) => {
                    self.take_text_bytes(bytes, size, &mut span_min, &mut span_max);
                }
                Object::Array(parts) => {
                    for part in parts {
                        match part {
                            Object::String(bytes, _) => {
                                self.take_text_bytes(bytes, size, &mut span_min, &mut span_max);
                            }
                            other => {
                                if let Some(adjust) = number_of(other) {
                                    let dx = (-adjust / 1000.0) * size * scale;
                                    self.x_min += dx;
                                    self.x_max += dx;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !span_min.is_finite() || !span_max.is_finite() {
            span_min = self.x_min.min(self.x_max);
            span_max = self.x_max.max(self.x_min);
        }
        let matrix = multiply(self.text, self.now.matrix);
        let (bottom, top) = (rise - size * 0.3, rise + size * 1.1);
        landing([span_min, bottom, span_max, top], matrix)
    }

    pub(super) fn image_box(&self) -> [f64; 4] {
        landing([0.0, 0.0, 1.0, 1.0], self.now.matrix)
    }

    pub(super) fn step(&mut self, operation: &Operation, rects: &[[f64; 4]]) -> bool {
        let number = |index: usize| {
            operation
                .operands
                .get(index)
                .and_then(number_of)
                .unwrap_or(0.0)
        };
        match operation.operator.as_str() {
            "q" => self.stack.push(self.now),
            "Q" => match self.stack.pop() {
                Some(saved) => self.now = saved,
                None => return true,
            },
            "cm" => {
                if let Some(matrix) = matrix_of(&operation.operands) {
                    self.now.matrix = multiply(matrix, self.now.matrix);
                }
            }
            "BT" => {
                self.text = IDENTITY;
                self.line = IDENTITY;
                self.x_min = 0.0;
                self.x_max = 0.0;
            }
            "Tf" => self.now.font_size = number(1),
            "TL" => self.now.leading = number(0),
            "Tc" => self.now.char_space = number(0),
            "Tw" => self.now.word_space = number(0),
            "Tz" => self.now.h_scale = number(0) / 100.0,
            "Ts" => self.now.rise = number(0),
            "Tm" => {
                if let Some(matrix) = matrix_of(&operation.operands) {
                    self.text = matrix;
                    self.line = matrix;
                    self.x_min = 0.0;
                    self.x_max = 0.0;
                }
            }
            "Td" => self.move_line(number(0), number(1)),
            "TD" => {
                self.now.leading = -number(1);
                self.move_line(number(0), number(1));
            }
            "T*" => self.move_line(0.0, -self.now.leading),
            "Tj" | "TJ" => return hits(self.advance_text(operation), rects),
            "'" => {
                self.move_line(0.0, -self.now.leading);
                return hits(self.advance_text(operation), rects);
            }
            "\"" => {
                self.now.word_space = number(0);
                self.now.char_space = number(1);
                self.move_line(0.0, -self.now.leading);
                return hits(self.advance_text(operation), rects);
            }
            "BI" => return hits(self.image_box(), rects),
            _ => {}
        }
        false
    }
}

pub(super) fn path_points_of(
    operation: &Operation,
    graphics: Matrix,
    out: &mut Vec<(f64, f64)>,
) -> bool {
    let num = |i: usize| operation.operands.get(i).and_then(number_of);
    match operation.operator.as_str() {
        "m" | "l" => {
            if let (Some(x), Some(y)) = (num(0), num(1)) {
                out.push(apply(graphics, x, y));
            }
            true
        }
        "c" => {
            for pair in [(0, 1), (2, 3), (4, 5)] {
                if let (Some(x), Some(y)) = (num(pair.0), num(pair.1)) {
                    out.push(apply(graphics, x, y));
                }
            }
            true
        }
        "v" | "y" => {
            for pair in [(0, 1), (2, 3)] {
                if let (Some(x), Some(y)) = (num(pair.0), num(pair.1)) {
                    out.push(apply(graphics, x, y));
                }
            }
            true
        }
        "re" => {
            if let (Some(x), Some(y), Some(w), Some(h)) = (num(0), num(1), num(2), num(3)) {
                out.push(apply(graphics, x, y));
                out.push(apply(graphics, x + w, y));
                out.push(apply(graphics, x, y + h));
                out.push(apply(graphics, x + w, y + h));
            }
            true
        }
        "h" => true,
        _ => false,
    }
}

pub(super) fn is_path_paint(operator: &str) -> bool {
    matches!(
        operator,
        "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*"
    )
}
