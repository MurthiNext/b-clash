use std::fmt::{Display, Write as _};

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

const fn lookup(key: &str) -> Option<&'static str> {
    let target = key.as_bytes();
    let mut low = 0;
    let mut high = ENTRIES.len();
    while low < high {
        let mid = low + (high - low) / 2;
        let (entry_key, value) = ENTRIES[mid];
        match cmp_bytes(target, entry_key.as_bytes()) {
            0 => return Some(value),
            order if order < 0 => high = mid,
            _ => low = mid + 1,
        }
    }
    None
}

const fn cmp_bytes(left: &[u8], right: &[u8]) -> i8 {
    let len = if left.len() < right.len() {
        left.len()
    } else {
        right.len()
    };
    let mut index = 0;
    while index < len {
        if left[index] != right[index] {
            return if left[index] < right[index] { -1 } else { 1 };
        }
        index += 1;
    }
    if left.len() < right.len() {
        -1
    } else if left.len() > right.len() {
        1
    } else {
        0
    }
}

#[doc(hidden)]
pub const fn require_template(key: &str, expected: usize) -> &'static str {
    let Some(template) = lookup(key) else {
        panic!("Unknown i18n key");
    };
    assert!(
        placeholder_count(template.as_bytes()) == expected,
        "i18n placeholder count mismatch"
    );
    template
}

const fn placeholder_count(bytes: &[u8]) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 1 < bytes.len() {
            match bytes[index + 1] {
                b'%' => index += 2,
                b's' => {
                    count += 1;
                    index += 2;
                }
                _ => index += 1,
            }
        } else {
            index += 1;
        }
    }
    count
}

#[doc(hidden)]
pub fn format_template(template: &str, args: &[&dyn Display]) -> String {
    let mut result = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    let mut next = 0;
    while let Some(character) = chars.next() {
        if character != '%' {
            result.push(character);
            continue;
        }
        match chars.peek() {
            Some('%') => {
                chars.next();
                result.push('%');
            }
            Some('s') => {
                chars.next();
                match args.get(next) {
                    Some(argument) => {
                        let _ = write!(result, "{argument}");
                    }
                    None => result.push_str("%s"),
                }
                next += 1;
            }
            _ => result.push('%'),
        }
    }
    result
}

#[macro_export]
macro_rules! t {
    ($key:literal) => {{
        const VALUE: &str = $crate::i18n::require_template($key, 0);
        VALUE
    }};
    ($key:literal, $($arg:expr),+ $(,)?) => {{
        const ARGS: usize = 0 $(+ { let _ = stringify!($arg); 1 })+;
        const TEMPLATE: &str = $crate::i18n::require_template($key, ARGS);
        $crate::i18n::format_template(TEMPLATE, &[$(&($arg) as &dyn ::std::fmt::Display),+])
    }};
}

#[cfg(test)]
mod tests {
    use super::{format_template, placeholder_count};

    #[test]
    fn counts_and_formats_placeholders() {
        assert_eq!(placeholder_count(b"hello"), 0);
        assert_eq!(placeholder_count(b"100%% done: %s / %s"), 2);
        assert_eq!(
            format_template("100%% done: %s / %s", &[&1, &2]),
            "100% done: 1 / 2"
        );
    }
}
