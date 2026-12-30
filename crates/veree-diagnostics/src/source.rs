/// A source file with a precomputed line table, for turning byte offsets
/// into 1-based line and column numbers.
#[derive(Clone, Debug)]
pub struct SourceFile {
    pub name: String,
    pub text: String,
    /// Where the file was read from, used to find the modules it uses.
    pub path: Option<std::path::PathBuf>,
    /// The offset of the file's first byte in its program. Spans are
    /// counted from the start of the program, so the files of a program
    /// get disjoint offsets (see [`Sources`]).
    pub base: u32,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> SourceFile {
        let text = text.into();
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        SourceFile {
            name: name.into(),
            text,
            path: None,
            base: 0,
            line_starts,
        }
    }

    /// The same file, remembering the path it was read from.
    pub fn at(mut self, path: impl Into<std::path::PathBuf>) -> SourceFile {
        self.path = Some(path.into());
        self
    }

    /// The same file, placed at `base` in its program.
    pub fn with_base(mut self, base: u32) -> SourceFile {
        self.base = base;
        self
    }

    /// One past the offset of the file's last byte in its program.
    pub fn end(&self) -> u32 {
        self.base + self.text.len() as u32
    }

    /// The offset within this file of a program offset.
    pub fn local(&self, offset: u32) -> u32 {
        offset.saturating_sub(self.base)
    }

    /// 1-based line and column (column counted in characters) of a
    /// program offset in this file.
    pub fn line_col(&self, offset: u32) -> (usize, usize) {
        let offset = (self.local(offset) as usize).min(self.text.len());
        let line = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.line_starts[line];
        let col = self.text[start..offset].chars().count();
        (line + 1, col + 1)
    }

    /// 1-based line number of a byte offset.
    pub fn line_of(&self, offset: u32) -> usize {
        self.line_col(offset).0
    }

    /// `name:line:col` for a byte offset.
    pub fn location(&self, offset: u32) -> String {
        let (line, col) = self.line_col(offset);
        format!("{}:{}:{}", self.name, line, col)
    }
}

/// The files of one program: the file given on the command line, then
/// the modules it uses. Each file's spans start at its `base`.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub files: Vec<SourceFile>,
}

impl Sources {
    pub fn one(file: SourceFile) -> Sources {
        Sources { files: vec![file] }
    }

    /// The offset where the next file added would start. Files are one
    /// byte apart, so an offset at the end of a file is still in it.
    pub fn next_base(&self) -> u32 {
        self.files.last().map_or(0, |f| f.end() + 1)
    }

    /// The file a program offset falls in.
    pub fn file_of(&self, offset: u32) -> &SourceFile {
        self.files
            .iter()
            .rev()
            .find(|f| f.base <= offset)
            .or(self.files.first())
            .expect("a program has at least one file")
    }

    /// `name:line:col` for a program offset.
    pub fn location(&self, offset: u32) -> String {
        self.file_of(offset).location(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_and_column() {
        let f = SourceFile::new("a.vr", "ab\ncd\n\nx");
        assert_eq!(f.line_col(0), (1, 1));
        assert_eq!(f.line_col(1), (1, 2));
        assert_eq!(f.line_col(3), (2, 1));
        assert_eq!(f.line_col(7), (4, 1));
        assert_eq!(f.location(4), "a.vr:2:2");
    }
}
