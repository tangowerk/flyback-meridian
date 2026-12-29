//! What stands in `$(( ))`: whole numbers of 64 bits.

use crate::{syntax::is_name, text};
use alloc::{format, string::String, vec::Vec};

/// Where names have their values.
pub trait Names {
    fn get(&self, name: &str) -> Option<String>;
    fn set(&mut self, name: &str, value: String);
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(i64),
    Name(String),
    Sign(&'static str),
}

/// Longer ones first.
const SIGNS: &[&str] = &[
    "<<=", ">>=", "**", "&&", "||", "==", "!=", "<=", ">=", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "++", "--", "+", "-", "*", "/", "%", "<", ">", "=", "!", "~", "&", "|", "^",
    "?", ":", "(", ")", ",",
];
/// From loose to tight.
const LEVELS: &[&[&str]] = &[&["||"], &["&&"], &["|"], &["^"], &["&"], &["==", "!="], &["<=", ">=", "<", ">"], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];
const DEEPEST: usize = 60;

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut all = Vec::new();
    let mut rest = text.trim_start();
    while let Some(c) = rest.chars().next() {
        let word: String = rest.chars().enumerate().take_while(|(i, c)| c.is_alphanumeric() || *c == '_' || *i == 0 && *c == '$').map(|(_, c)| c).collect();
        let len = if word.is_empty() {
            let sign = SIGNS.iter().find(|s| rest.starts_with(**s)).ok_or_else(|| format!("$((: {c} isn't known"))?;
            all.push(Token::Sign(sign));
            sign.len()
        } else {
            all.push(match text::number(&word) {
                Some(n) => Token::Number(n as i64),
                None if is_name(&word) => Token::Name(word.clone()),
                None => return Err(format!("$((: {word} isn't a number")),
            });
            word.len()
        };
        rest = rest[len..].trim_start();
    }
    Ok(all)
}

/// The names in it, for whoever has to fetch their values first.
pub fn names(text: &str) -> Vec<String> {
    tokens(text).unwrap_or_default().into_iter().filter_map(|t| if let Token::Name(n) = t { Some(n) } else { None }).collect()
}

/// A number with a sign, as a value has it; empty is 0.
pub fn value(text: &str) -> Option<i64> {
    let text = text.trim();
    match text.strip_prefix('-') {
        _ if text.is_empty() => Some(0),
        Some(rest) => text::number(rest).map(|n| (n as i64).wrapping_neg()),
        None => text::number(text.strip_prefix('+').unwrap_or(text)).map(|n| n as i64),
    }
}

pub fn calc(text: &str, names: &mut dyn Names) -> Result<i64, String> {
    let mut c = Calc { tokens: tokens(text)?, at: 0, names, depth: 0, skip: 0 };
    if c.tokens.is_empty() {
        return Ok(0);
    }
    let n = c.all()?;
    if c.at < c.tokens.len() { Err(format!("$(({}: what is this?", text.trim())) } else { Ok(n) }
}

struct Calc<'a> {
    tokens: Vec<Token>,
    at: usize,
    names: &'a mut dyn Names,
    depth: usize,
    /// More than 0: only read, not done.
    skip: usize,
}

impl Calc<'_> {
    fn sign(&mut self, signs: &[&'static str]) -> Option<&'static str> {
        let Some(Token::Sign(s)) = self.tokens.get(self.at) else { return None };
        let found = signs.iter().find(|x| *x == s)?;
        self.at += 1;
        Some(found)
    }

    fn get(&self, name: &str) -> Result<i64, String> {
        let text = self.names.get(name).unwrap_or_default();
        value(&text).ok_or_else(|| format!("{name}: {text} isn't a number"))
    }

    fn set(&mut self, name: &str, n: i64) {
        if self.skip == 0 {
            self.names.set(name, format!("{n}"));
        }
    }

    fn all(&mut self) -> Result<i64, String> {
        let mut n = self.assign()?;
        while self.sign(&[","]).is_some() {
            n = self.assign()?;
        }
        Ok(n)
    }

    fn assign(&mut self) -> Result<i64, String> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("$((: too many things inside each other".into());
        }
        let n = self.assign_inner();
        self.depth -= 1;
        n
    }

    fn assign_inner(&mut self) -> Result<i64, String> {
        if let Some(Token::Name(name)) = self.tokens.get(self.at).cloned() {
            self.at += 1;
            if let Some(sign) = self.sign(&["=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="]) {
                let right = self.assign()?;
                let n = if sign == "=" { right } else { self.work(&sign[..sign.len() - 1], self.get(&name)?, right)? };
                self.set(&name, n);
                return Ok(n);
            }
            self.at -= 1;
        }
        let n = self.level(0)?;
        if self.sign(&["?"]).is_none() {
            return Ok(n);
        }
        self.skip += (n == 0) as usize;
        let yes = self.assign();
        self.skip -= (n == 0) as usize;
        let yes = yes?;
        self.sign(&[":"]).ok_or("$((: a : is missing behind ?")?;
        self.skip += (n != 0) as usize;
        let no = self.assign();
        self.skip -= (n != 0) as usize;
        Ok(if n != 0 { yes } else { no? })
    }

    fn level(&mut self, level: usize) -> Result<i64, String> {
        let Some(signs) = LEVELS.get(level) else { return self.power() };
        let mut left = self.level(level + 1)?;
        while let Some(sign) = self.sign(signs) {
            // What doesn't count any more isn't done either.
            let decided = sign == "&&" && left == 0 || sign == "||" && left != 0;
            self.skip += decided as usize;
            let right = self.level(level + 1);
            self.skip -= decided as usize;
            left = self.work(sign, left, right?)?;
        }
        Ok(left)
    }

    fn work(&self, sign: &str, a: i64, b: i64) -> Result<i64, String> {
        Ok(match sign {
            "+" => a.wrapping_add(b),
            "-" => a.wrapping_sub(b),
            "*" => a.wrapping_mul(b),
            "/" | "%" if b == 0 && self.skip > 0 => 0,
            "/" | "%" if b == 0 => return Err("$((: can't divide by 0".into()),
            "/" => a.wrapping_div(b),
            "%" => a.wrapping_rem(b),
            "<<" => a.wrapping_shl(b as u32),
            ">>" => a.wrapping_shr(b as u32),
            "&" => a & b,
            "|" => a | b,
            "^" => a ^ b,
            "==" => (a == b) as i64,
            "!=" => (a != b) as i64,
            "<" => (a < b) as i64,
            ">" => (a > b) as i64,
            "<=" => (a <= b) as i64,
            ">=" => (a >= b) as i64,
            "&&" => (a != 0 && b != 0) as i64,
            _ => (a != 0 || b != 0) as i64,
        })
    }

    /// `2 ** 3`, as bash has it: from the right.
    fn power(&mut self) -> Result<i64, String> {
        let left = self.one()?;
        if self.sign(&["**"]).is_none() {
            return Ok(left);
        }
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("$((: too many things inside each other".into());
        }
        let right = self.power()?;
        self.depth -= 1;
        let right = u32::try_from(right).map_err(|_| String::from("$((: ** with a number below 0"))?;
        Ok(left.wrapping_pow(right))
    }

    fn one(&mut self) -> Result<i64, String> {
        if let Some(sign) = self.sign(&["-", "+", "!", "~", "++", "--"]) {
            if sign.len() == 2 {
                let Some(Token::Name(name)) = self.tokens.get(self.at).cloned() else { return Err(format!("$((: a name is missing behind {sign}")) };
                self.at += 1;
                let n = self.get(&name)?.wrapping_add(if sign == "++" { 1 } else { -1 });
                self.set(&name, n);
                return Ok(n);
            }
            self.depth += 1;
            if self.depth > DEEPEST {
                return Err("$((: too many things inside each other".into());
            }
            let n = self.one()?;
            self.depth -= 1;
            return Ok(match sign {
                "-" => n.wrapping_neg(),
                "!" => (n == 0) as i64,
                "~" => !n,
                _ => n,
            });
        }
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        match token {
            Some(Token::Number(n)) => Ok(n),
            Some(Token::Name(name)) => {
                let n = self.get(&name)?;
                if let Some(sign) = self.sign(&["++", "--"]) {
                    self.set(&name, n.wrapping_add(if sign == "++" { 1 } else { -1 }));
                }
                Ok(n)
            }
            Some(Token::Sign("(")) => {
                let n = self.all()?;
                self.sign(&[")"]).ok_or("$((: a ) is missing")?;
                Ok(n)
            }
            _ => Err("$((: a number is missing".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeMap, string::ToString};

    impl Names for BTreeMap<String, String> {
        fn get(&self, name: &str) -> Option<String> {
            BTreeMap::get(self, name).cloned()
        }
        fn set(&mut self, name: &str, value: String) {
            self.insert(name.into(), value);
        }
    }

    #[test]
    fn numbers() {
        let mut names = BTreeMap::from([("a".to_string(), "7".to_string()), ("minus".into(), "-3".into()), ("word".into(), "x".into())]);
        for (text, n) in [
            ("1 + 2 * 3", 7), ("(1 + 2) * 3", 9), ("7 / 2 - 10 % 4", 1), ("-7 / 2", -3), ("2 - 3 - 4", -5), ("a * a", 49), ("minus + 1", -2), ("nothing", 0), ("", 0), ("$ff + 0x10", 271), ("1 << 4 | 1", 17),
            ("3 > 2 && 2 > 1", 1), ("0 && 1 / 0", 0), ("1 || 1 / 0", 1), ("a > 5 ? 10 : 1 / 0", 10), ("!a", 0), ("~0", -1), ("b = 4, b += 2, b", 6), ("b++ + b", 13), ("--b", 6), ("- -3", 3),
            ("9223372036854775807 + 1", i64::MIN), ("0 && (c = 5)", 0), ("c", 0),
        ] {
            assert_eq!(calc(text, &mut names), Ok(n), "{text}");
        }
        for text in ["1 +", "1 2", "(1", "1 / 0", "word", "3x", "1 @ 2", "= 3", "1 ? 2"] {
            assert!(calc(text, &mut names).is_err(), "{text}");
        }
        assert!(calc(&"(".repeat(5000), &mut names).is_err() && calc(&"-".repeat(5001), &mut names).is_err());
    }
}
