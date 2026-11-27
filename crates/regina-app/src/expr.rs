//! Sayı alanlarına yazılan basit ifadeler.
//!
//! - Dört işlem ve parantez: `1920/2`, `(3 + 4) * 2`
//! - Göreli değişiklik: `+10` (mevcut değere ekle), `*2`, `/4` (mevcut değeri çarp / böl)
//! - Ondalık virgül (`1,5`) ve birim ekleri (`%`, `px`, `°`, `sn`) kabul edilir.

/// İfadeyi değerlendirir. `current`: alanın şu anki değeri (göreli işlemler için).
pub fn eval(input: &str, current: f64) -> Option<f64> {
    let mut s: String = input
        .trim()
        .trim_end_matches(|c: char| c.is_alphabetic() || c == '%' || c == '°' || c == ' ')
        .replace(',', ".");
    s.retain(|c| !c.is_whitespace());
    if s.is_empty() {
        return None;
    }
    let (rel, body) = match s.as_bytes()[0] {
        b'+' if s.len() > 1 => (Some('+'), &s[1..]),
        b'*' => (Some('*'), &s[1..]),
        b'/' => (Some('/'), &s[1..]),
        _ => (None, s.as_str()),
    };
    let mut p = Parser { s: body.as_bytes(), i: 0 };
    let v = p.expr()?;
    if p.i != p.s.len() || !v.is_finite() {
        return None;
    }
    let out = match rel {
        Some('+') => current + v,
        Some('*') => current * v,
        Some('/') if v != 0.0 => current / v,
        Some(_) => return None,
        None => v,
    };
    out.is_finite().then_some(out)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(c) = self.peek() {
            match c {
                b'+' => {
                    self.i += 1;
                    v += self.term()?;
                }
                b'-' => {
                    self.i += 1;
                    v -= self.term()?;
                }
                _ => break,
            }
        }
        Some(v)
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.factor()?;
        while let Some(c) = self.peek() {
            match c {
                b'*' => {
                    self.i += 1;
                    v *= self.factor()?;
                }
                b'/' => {
                    self.i += 1;
                    let d = self.factor()?;
                    if d == 0.0 {
                        return None;
                    }
                    v /= d;
                }
                _ => break,
            }
        }
        Some(v)
    }

    fn factor(&mut self) -> Option<f64> {
        match self.peek()? {
            b'-' => {
                self.i += 1;
                Some(-self.factor()?)
            }
            b'+' => {
                self.i += 1;
                self.factor()
            }
            b'(' => {
                self.i += 1;
                let v = self.expr()?;
                if self.peek()? != b')' {
                    return None;
                }
                self.i += 1;
                Some(v)
            }
            _ => {
                let start = self.i;
                while matches!(self.peek(), Some(b'0'..=b'9' | b'.')) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::eval;

    #[test]
    fn arithmetic_and_relative() {
        assert_eq!(eval("1920/2", 0.0), Some(960.0));
        assert_eq!(eval("(3 + 4) * 2", 0.0), Some(14.0));
        assert_eq!(eval("-5", 10.0), Some(-5.0));
        assert_eq!(eval("+10", 5.0), Some(15.0));
        assert_eq!(eval("*2", 5.0), Some(10.0));
        assert_eq!(eval("/4", 8.0), Some(2.0));
        assert_eq!(eval("1,5", 0.0), Some(1.5));
        assert_eq!(eval("50 %", 0.0), Some(50.0));
        assert_eq!(eval("90°", 0.0), Some(90.0));
        assert_eq!(eval("12 px", 0.0), Some(12.0));
        assert_eq!(eval("2*", 0.0), None);
        assert_eq!(eval("1/0", 0.0), None);
        assert_eq!(eval("abc", 0.0), None);
    }
}
