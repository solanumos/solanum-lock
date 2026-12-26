use solanum_common::words::t;

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const MARKS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+[]{};:`", "'\",.<>/?\\|~"];

#[derive(Clone, Copy, PartialEq)]
pub enum Stroke {
    Letter(char),
    Shift,
    Signs,
    Delete,
    Enter,
}

pub struct Cap {
    pub stroke: Stroke,
    pub label: String,
    pub span: i32,
    pub lit: bool,
}

#[derive(Default)]
pub struct Keys {
    pub shown: bool,
    shifted: bool,
    signs: bool,
}

impl Keys {
    fn cased(&self, letter: char) -> char {
        if self.shifted {
            letter.to_ascii_uppercase()
        } else {
            letter
        }
    }

    pub fn rows(&self) -> Vec<Vec<Cap>> {
        let letter = |letter: char| Cap {
            stroke: Stroke::Letter(letter),
            label: self.cased(letter).to_string(),
            span: 1,
            lit: false,
        };
        let word = |stroke, label: &str, span, lit| Cap {
            stroke,
            label: t(label, &[]),
            span,
            lit,
        };
        let signs = if self.signs { "abc" } else { "?123" };
        let mut last = vec![
            word(Stroke::Signs, signs, 2, false),
            word(Stroke::Letter(' '), "SPACE", 4, false),
            word(Stroke::Delete, "DELETE", 2, false),
            word(Stroke::Enter, "ENTER", 2, false),
        ];
        if !self.signs {
            last.insert(0, word(Stroke::Shift, "SHIFT", 2, self.shifted));
        }
        let rows = if self.signs { MARKS } else { LETTERS };
        let mut rows: Vec<Vec<Cap>> = rows
            .iter()
            .map(|row| row.chars().map(letter).collect())
            .collect();
        rows.push(last);
        rows
    }

    pub fn shift(&mut self) {
        self.shifted = !self.shifted;
    }

    pub fn turn(&mut self) {
        self.signs = !self.signs;
        self.shifted = false;
    }

    pub fn typed(&mut self, letter: char) -> char {
        let typed = self.cased(letter);
        self.shifted = false;
        typed
    }
}
