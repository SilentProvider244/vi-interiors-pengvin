//! What is said to the player in the corner of the screen. PengVIn's box there has one line of some 50 letters, cuts off what is longer, and its
//! type has no letters with dots: so a longer text goes into several boxes, which stand under one another, and "ä" is written "ae".

/// Letters in a line: as many as fit, also where many of them are wide.
const LINE: usize = 48;
/// As many boxes as PengVIn shows at once.
const MOST: usize = 5;

fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for letter in text.chars() {
        match letter {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'Ä' => out.push_str("Ae"),
            'Ö' => out.push_str("Oe"),
            'Ü' => out.push_str("Ue"),
            'ß' => out.push_str("ss"),
            other => out.push(other),
        }
    }
    out
}

/// The text in lines that fit, broken between words.
pub fn lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in plain(text).split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= LINE => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines.truncate(MOST);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_broken_between_words_and_has_no_dots() {
        let text = "Nähe Straße über Öl: eine alte Kamera aus einem Haus in deiner Nähe. Es ist auf der Karte markiert.";
        let all = lines(text);
        assert!(all.len() == 3 && all.iter().all(|line| line.chars().count() <= LINE && line.is_ascii()));
        assert_eq!(all.join(" "), plain(text));
        assert_eq!(lines("kurz"), ["kurz"]);
        assert!(lines("  ").is_empty());
    }
}
