//! Shapes made of lines and curves, read from the notation of an SVG path.

use windows_numerics::Vector2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    /// Begins a figure of its own.
    Move(Vector2),
    Line(Vector2),
    /// Two points that pull on the curve, and its end.
    Curve([Vector2; 3]),
    Close,
}

#[derive(Debug, Default, PartialEq)]
pub struct Shape(pub(super) Vec<Step>);

impl Shape {
    /// Knows as much of the notation as the app's own shapes need: `M`, `L`, `H`,
    /// `V`, `C` and `Z`, all from the corner and none left out. `None` for the rest.
    pub fn parse(path: &str) -> Option<Self> {
        let mut steps = Vec::new();
        let mut at = Vector2 { x: 0.0, y: 0.0 };
        let mut rest = path.trim_start();
        while let Some(letter) = rest.chars().next() {
            let after = rest.get(letter.len_utf8()..)?;
            let end = after
                .find(|c: char| c.is_ascii_alphabetic())
                .unwrap_or(after.len());
            let (numbers, next) = after.split_at(end);
            let numbers: Vec<f32> = numbers
                .split([' ', ','])
                .filter(|number| !number.is_empty())
                .map(|number| number.parse().ok())
                .collect::<Option<_>>()?;
            let step = match (letter, numbers.as_slice()) {
                _ if steps.is_empty() && letter != 'M' => return None,
                ('M', &[x, y]) => Step::Move(Vector2 { x, y }),
                ('L', &[x, y]) => Step::Line(Vector2 { x, y }),
                ('H', &[x]) => Step::Line(Vector2 { x, ..at }),
                ('V', &[y]) => Step::Line(Vector2 { y, ..at }),
                ('C', &[ax, ay, bx, by, x, y]) => Step::Curve([
                    Vector2 { x: ax, y: ay },
                    Vector2 { x: bx, y: by },
                    Vector2 { x, y },
                ]),
                ('Z', []) => Step::Close,
                _ => return None,
            };
            if let Step::Move(to) | Step::Line(to) | Step::Curve([_, _, to]) = step {
                at = to;
            }
            steps.push(step);
            rest = next;
        }
        (!steps.is_empty()).then_some(Self(steps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_icons_use_and_nothing_else() {
        let at = |x, y| Vector2 { x, y };
        assert_eq!(
            Shape::parse("M1 2H3V-4.5L5,6C1 1 2 2 3 3ZM0 0"),
            Some(Shape(vec![
                Step::Move(at(1.0, 2.0)),
                Step::Line(at(3.0, 2.0)),
                Step::Line(at(3.0, -4.5)),
                Step::Line(at(5.0, 6.0)),
                Step::Curve([at(1.0, 1.0), at(2.0, 2.0), at(3.0, 3.0)]),
                Step::Close,
                Step::Move(at(0.0, 0.0)),
            ]))
        );
        for wrong in [
            "",
            "L1 2",
            "M1",
            "M1 2 3 4",
            "M1 2l3 4",
            "M1 2A1 1 0 0 1 2 2",
            "M1 é",
        ] {
            assert_eq!(Shape::parse(wrong), None, "{wrong:?}");
        }
    }
}
