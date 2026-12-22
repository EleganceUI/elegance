//! Parsing SVG path data.

use super::Path;
use crate::Point;
use elg_core::Error;

/// Maximum byte length of SVG input included in a parse error message.
const MAX_ERROR_SNIPPET: usize = 128;

fn error_snippet(data: &str) -> String {
    if data.len() <= MAX_ERROR_SNIPPET {
        data.to_owned()
    } else {
        let end = data.floor_char_boundary(MAX_ERROR_SNIPPET);
        format!("{}…", &data[..end])
    }
}

struct Reader<'a> {
    data: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn error(&self, what: &str) -> Error {
        Error::usage(format!(
            "Path::svg(): {what} at position {} of \"{}\"",
            self.at,
            error_snippet(self.data)
        ))
    }

    fn skip_separators(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            self.at += 1;
        }
    }

    fn at_end(&mut self) -> bool {
        self.skip_separators();
        self.at >= self.bytes.len()
    }

    fn peek_command(&mut self) -> Option<u8> {
        self.skip_separators();
        self.bytes
            .get(self.at)
            .copied()
            .filter(|b| b.is_ascii_alphabetic() && !matches!(b, b'e' | b'E'))
    }

    fn at_number(&mut self) -> bool {
        self.skip_separators();
        self.bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
    }

    /// Reads the longest `[-]digits[.digits][(e|E)[+-]digits]` at the cursor.
    fn number(&mut self) -> Result<f32, Error> {
        self.skip_separators();
        let mut end = self.at;
        let digits = |from: usize| {
            self.bytes[from..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count()
        };
        let begin = if self.bytes.get(end) == Some(&b'+') {
            end += 1;
            end
        } else {
            let start = end;
            if self.bytes.get(end) == Some(&b'-') {
                end += 1;
            }
            start
        };
        let whole = digits(end);
        end += whole;
        let mut fraction = 0;
        if self.bytes.get(end) == Some(&b'.') {
            fraction = digits(end + 1);
            end += 1 + fraction;
        }
        if whole + fraction == 0 {
            return Err(self.error("expected a number"));
        }
        if matches!(self.bytes.get(end), Some(b'e' | b'E')) {
            let mut exponent = end + 1;
            if matches!(self.bytes.get(exponent), Some(b'+' | b'-')) {
                exponent += 1;
            }
            let count = digits(exponent);
            if count > 0 {
                end = exponent + count;
            }
        }
        match self.data[begin..end].parse::<f32>() {
            Ok(value) if value.is_finite() && value.abs() <= 1e9 => {
                self.at = end;
                Ok(value)
            }
            _ => Err(self.error("expected a finite number of at most 10^9")),
        }
    }

    fn flag(&mut self) -> Result<bool, Error> {
        self.skip_separators();
        let flag = match self.bytes.get(self.at) {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err(self.error("expected an arc flag (0 or 1)")),
        };
        self.at += 1;
        Ok(flag)
    }

    fn point(&mut self, base: Point) -> Result<Point, Error> {
        let x = self.number()?;
        let y = self.number()?;
        Ok(Point::new(x + base.x, y + base.y))
    }
}

impl Path {
    /// Parses SVG path data (`M`, `L`, `H`, `V`, `C`, `S`, `Q`, `T`, `A` and `Z`, absolute or
    /// relative) into a path.
    ///
    /// Numbers are limited to a magnitude of 10^9. Arc flags may be written without separators.
    /// Returns a usage error that names the position of the first problem.
    pub fn svg(data: &str) -> Result<Path, Error> {
        let mut reader = Reader {
            data,
            bytes: data.as_bytes(),
            at: 0,
        };
        let mut path = Path::new();
        let (mut current, mut start, mut last_control) =
            (Point::default(), Point::default(), Point::default());
        let mut command = 0_u8;
        let mut last_command = 0_u8;
        while !reader.at_end() {
            if let Some(letter) = reader.peek_command() {
                command = letter;
                reader.at += 1;
            } else if command == 0 {
                return Err(reader.error("expected a command"));
            }
            let relative = command.is_ascii_lowercase();
            let kind = command.to_ascii_uppercase();
            let base = if relative { current } else { Point::default() };
            match kind {
                b'M' => {
                    current = reader.point(base)?;
                    start = current;
                    path.move_to(current);
                    command = if relative { b'l' } else { b'L' };
                }
                b'L' => {
                    current = reader.point(base)?;
                    path.line_to(current);
                }
                b'H' => {
                    current.x = reader.number()? + base.x;
                    path.line_to(current);
                }
                b'V' => {
                    current.y = reader.number()? + base.y;
                    path.line_to(current);
                }
                b'C' | b'S' => {
                    let reflected = if matches!(last_command, b'C' | b'S') {
                        Point::new(
                            current.x * 2.0 - last_control.x,
                            current.y * 2.0 - last_control.y,
                        )
                    } else {
                        current
                    };
                    let first = if kind == b'C' {
                        reader.point(base)?
                    } else {
                        reflected
                    };
                    let second = reader.point(base)?;
                    let end = reader.point(base)?;
                    path.cubic_to(first, second, end);
                    last_control = second;
                    current = end;
                }
                b'Q' | b'T' => {
                    let reflected = if matches!(last_command, b'Q' | b'T') {
                        Point::new(
                            current.x * 2.0 - last_control.x,
                            current.y * 2.0 - last_control.y,
                        )
                    } else {
                        current
                    };
                    let control = if kind == b'Q' {
                        reader.point(base)?
                    } else {
                        reflected
                    };
                    let end = reader.point(base)?;
                    path.quad_to(control, end);
                    last_control = control;
                    current = end;
                }
                b'A' => {
                    let rx = reader.number()?;
                    let ry = reader.number()?;
                    let rotation = reader.number()?;
                    let large = reader.flag()?;
                    let sweep = reader.flag()?;
                    let end = reader.point(base)?;
                    path.arc_to(rx, ry, rotation, large, sweep, end);
                    current = end;
                }
                b'Z' => {
                    path.close();
                    current = start;
                }
                _ => {
                    return Err(Error::usage(format!(
                        "Path::svg(): unknown command '{}' at position {} of \"{}\"",
                        command as char,
                        reader.at - 1,
                        error_snippet(data)
                    )));
                }
            }
            last_command = kind;
            if kind == b'Z' {
                command = 0;
            } else if !reader.at_end() && reader.peek_command().is_none() && !reader.at_number() {
                return Err(reader.error("unexpected character"));
            }
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Segment;

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    fn segments(data: &str) -> Vec<Segment> {
        Path::svg(data).unwrap().segments().collect()
    }

    #[test]
    fn lines_and_implicit_repetition() {
        assert_eq!(
            segments("M 0 0 10 0 l 0,5 H20 v-1 z"),
            [
                Segment::Move(p(0.0, 0.0)),
                Segment::Line(p(10.0, 0.0)),
                Segment::Line(p(10.0, 5.0)),
                Segment::Line(p(20.0, 5.0)),
                Segment::Line(p(20.0, 4.0)),
                Segment::Close,
            ]
        );
    }

    #[test]
    fn numbers_follow_the_usual_grammar() {
        assert_eq!(
            segments("M1.5.5L-.5e1-2"),
            [Segment::Move(p(1.5, 0.5)), Segment::Line(p(-5.0, -2.0))]
        );
    }

    #[test]
    fn smooth_curves_reflect_the_previous_control_point() {
        let s = segments("M0 0 C 0 10 10 10 10 0 S 20 -10 20 0");
        assert_eq!(
            s[2],
            Segment::Cubic(p(10.0, -10.0), p(20.0, -10.0), p(20.0, 0.0))
        );
        let q = segments("M0 0 Q 5 5 10 0 T 20 0");
        assert_eq!(q[2], Segment::Quad(p(15.0, -5.0), p(20.0, 0.0)));
        // Without a preceding curve the first control point is the current point.
        assert_eq!(
            segments("M0 0 S 1 1 2 2")[1],
            Segment::Cubic(p(0.0, 0.0), p(1.0, 1.0), p(2.0, 2.0))
        );
    }

    #[test]
    fn arc_flags_need_no_separators() {
        let path = Path::svg("M0 0 a5 5 0 1110 0").unwrap();
        assert_eq!(path.current_point(), p(10.0, 0.0));
    }

    #[test]
    fn errors_name_the_problem_and_the_position() {
        let message = |data: &str| Path::svg(data).unwrap_err().message().to_owned();
        assert!(message("5 5").contains("expected a command at position 0"));
        assert!(message("M 1").contains("expected a number at position 3"));
        assert!(
            message("M 1e10 0").contains("expected a finite number of at most 10^9 at position 2")
        );
        assert!(message("M0 0 X").contains("unknown command 'X' at position 5"));
        assert!(message("M0 0 A1 1 0 2 0 1 1").contains("expected an arc flag (0 or 1)"));
        assert!(message("M0 0 z 1 1").contains("expected a command"));
        assert!(message("M0 0 L1 1 #").contains("unexpected character"));
        assert!(message("M0 0 L1 1e").contains("unexpected character"));
    }
}
