use std::{collections::HashMap, fmt::Write as _, sync::OnceLock};

static TRANSLATIONS: OnceLock<HashMap<String, String>> = OnceLock::new();

fn translations() -> &'static HashMap<String, String> {
    TRANSLATIONS.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/lang/zh_cn.json"))
            .expect("Invalid language file assets/lang/zh_cn.json")
    })
}

pub fn get(key: &'static str) -> &'static str {
    translations().get(key).map_or(key, String::as_str)
}

pub fn format(key: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    let template = get(key);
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
