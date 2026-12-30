use std::{
    collections::HashSet,
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

const LANG_FILE: &str = "assets/lang/zh_cn.json";

fn main() {
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/logo.ico");
    println!("cargo:rerun-if-changed={LANG_FILE}");

    generate_i18n(Path::new(LANG_FILE));

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile("assets/windows.rc", embed_resource::NONE)
            .manifest_required()
            .expect("Failed to embed the Windows executable icon");
    }
}

fn generate_i18n(path: &Path) {
    let source = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("Failed to read language file {}: {error}", path.display()));
    let mut entries = parse_flat_json(&source)
        .unwrap_or_else(|error| panic!("Invalid language file {}: {error}", path.display()));
    entries.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));

    let mut code = String::from("const ENTRIES: &[(&str, &str)] = &[\n");
    for (key, value) in &entries {
        let _ = writeln!(code, "    ({key:?}, {value:?}),");
    }
    code.push_str("];\n");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    fs::write(out_dir.join("i18n.rs"), code).expect("Failed to write generated i18n table");
}

fn parse_flat_json(input: &str) -> Result<Vec<(String, String)>, String> {
    let mut parser = JsonParser::new(input.strip_prefix('\u{feff}').unwrap_or(input));
    parser.parse_object()
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn parse_object(&mut self) -> Result<Vec<(String, String)>, String> {
        self.skip_whitespace();
        self.expect_byte(b'{')?;
        self.skip_whitespace();

        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.skip_whitespace();
            return self.finish(entries);
        }

        loop {
            self.skip_whitespace();
            let key = self.parse_string()?;
            if !seen.insert(key.clone()) {
                return Err(format!("duplicate key {key:?}"));
            }
            self.skip_whitespace();
            self.expect_byte(b':')?;
            self.skip_whitespace();
            let value = self.parse_string()?;
            entries.push((key, value));

            self.skip_whitespace();
            match self.next() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }

        self.skip_whitespace();
        self.finish(entries)
    }

    fn finish(&self, entries: Vec<(String, String)>) -> Result<Vec<(String, String)>, String> {
        if self.pos == self.bytes.len() {
            Ok(entries)
        } else {
            Err(format!("unexpected trailing content at byte {}", self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut result = String::new();
        let mut chunk_start = self.pos;

        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'"' => {
                    result.push_str(self.slice(chunk_start, self.pos)?);
                    self.pos += 1;
                    return Ok(result);
                }
                b'\\' => {
                    result.push_str(self.slice(chunk_start, self.pos)?);
                    self.pos += 1;
                    let ch = self.parse_escape()?;
                    result.push(ch);
                    chunk_start = self.pos;
                }
                0x00..=0x1f => {
                    return Err(format!("unescaped control character at byte {}", self.pos));
                }
                _ => self.pos += 1,
            }
        }
        Err("unterminated string literal".to_owned())
    }

    fn parse_escape(&mut self) -> Result<char, String> {
        match self.next() {
            Some(b'"') => Ok('"'),
            Some(b'\\') => Ok('\\'),
            Some(b'/') => Ok('/'),
            Some(b'b') => Ok('\u{0008}'),
            Some(b'f') => Ok('\u{000c}'),
            Some(b'n') => Ok('\n'),
            Some(b'r') => Ok('\r'),
            Some(b't') => Ok('\t'),
            Some(b'u') => self.parse_unicode_escape(),
            _ => Err(format!("invalid escape sequence at byte {}", self.pos)),
        }
    }

    fn parse_unicode_escape(&mut self) -> Result<char, String> {
        let code = self.parse_hex4()?;
        if (0xD800..=0xDBFF).contains(&code) {
            if self.next() != Some(b'\\') || self.next() != Some(b'u') {
                return Err(format!("unpaired high surrogate at byte {}", self.pos));
            }
            let low = self.parse_hex4()?;
            if !(0xDC00..=0xDFFF).contains(&low) {
                return Err(format!("invalid low surrogate at byte {}", self.pos));
            }
            let scalar = 0x10000 + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
            char::from_u32(scalar).ok_or_else(|| "invalid unicode scalar".to_owned())
        } else {
            char::from_u32(u32::from(code))
                .ok_or_else(|| format!("invalid unicode escape at byte {}", self.pos))
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let start = self.pos;
        let end = start + 4;
        if end > self.bytes.len() {
            return Err("truncated unicode escape".to_owned());
        }
        self.pos = end;
        let hex = self.slice(start, end)?;
        u16::from_str_radix(hex, 16)
            .map_err(|_| format!("invalid hex escape {hex:?} at byte {start}"))
    }

    fn slice(&self, start: usize, end: usize) -> Result<&'a str, String> {
        std::str::from_utf8(&self.bytes[start..end])
            .map_err(|_| format!("invalid UTF-8 at byte {start}"))
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        match self.next() {
            Some(byte) if byte == expected => Ok(()),
            _ => Err(format!(
                "expected '{}' at byte {}",
                expected as char, self.pos
            )),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.pos += 1;
        Some(byte)
    }
}
