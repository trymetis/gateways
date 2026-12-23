use std::fmt::Write;

use icalendar::Property;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub name: &'static str,
    pub lines: Vec<Property>,
    pub blocks: Vec<Self>,
}

impl Block {
    pub fn write(self, out: &mut String) -> Result<(), std::fmt::Error> {
        write!(out, "BEGIN:{}\r\n", self.name)?;
        for line in self.lines {
            let line: String = line.try_into()?;
            out.push_str(&line);
        }
        for block in self.blocks {
            block.write(out)?;
        }
        write!(out, "END:{}\r\n", self.name)
    }
}

pub fn single_line(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '"' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}
