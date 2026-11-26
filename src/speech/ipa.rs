// Longest spellings first. Vowels absent from the US voice use its nearest
// equivalent; an unknown segment rejects the transcription as a whole.
const PHONES: &[(&str, &str)] = &[
    ("tʃ", "ch"),
    ("dʒ", "jh"),
    ("eɪ", "ey"),
    ("ɛɪ", "ey"),
    ("əʊ", "ow"),
    ("oʊ", "ow"),
    ("aɪ", "ay"),
    ("ɑɪ", "ay"),
    ("aʊ", "aw"),
    ("ɑʊ", "aw"),
    ("ɔɪ", "oy"),
    ("ɜːɹ", "er"),
    ("əɹ", "axr"),
    ("əl̩", "el"),
    ("l̩", "el"),
    ("n̩", "en"),
    ("m̩", "em"),
    ("i", "iy"),
    ("ɪ", "ih"),
    ("e", "ey"),
    ("ɛ", "eh"),
    ("æ", "ae"),
    ("a", "ae"),
    ("ɑ", "aa"),
    ("ɒ", "aa"),
    ("ɔ", "ao"),
    ("o", "ow"),
    ("ʊ", "uh"),
    ("u", "uw"),
    ("ʌ", "ah"),
    ("ɐ", "ah"),
    ("ə", "ax"),
    ("ɝ", "er"),
    ("ɚ", "axr"),
    ("ɜ", "er"),
    ("p", "p"),
    ("b", "b"),
    ("t", "t"),
    ("d", "d"),
    ("k", "k"),
    ("ɡ", "g"),
    ("g", "g"),
    ("f", "f"),
    ("v", "v"),
    ("θ", "th"),
    ("ð", "dh"),
    ("s", "s"),
    ("z", "z"),
    ("ʃ", "sh"),
    ("ʒ", "zh"),
    ("h", "hh"),
    ("m", "m"),
    ("n", "n"),
    ("ŋ", "ng"),
    ("l", "l"),
    ("ɫ", "l"),
    ("ɹ", "r"),
    ("r", "r"),
    ("j", "y"),
    ("w", "w"),
    ("ɾ", "dx"),
];

pub fn phones(ipa: &str) -> Option<String> {
    let normalized = ipa
        .trim()
        .trim_matches(['/', '[', ']'])
        .replace(['͡', '͜'], "")
        .replace("(ɹ)", "ɹ")
        .replace("(r)", "r");
    let mut rest = normalized.as_str();
    let mut result = vec!["pau".to_owned()];
    let mut stressed = false;
    while let Some(ch) = rest.chars().next() {
        if matches!(ch, 'ˈ' | 'ˌ' | '.' | ' ') {
            if result.len() > 1 && result.last().is_some_and(|s| s != "-") {
                result.push("-".into());
            }
            stressed = matches!(ch, 'ˈ' | 'ˌ');
            rest = &rest[ch.len_utf8()..];
        } else if matches!(ch, 'ː' | 'ˑ' | 'ʰ' | '̯') {
            rest = &rest[ch.len_utf8()..];
        } else {
            let &(symbol, phone) = PHONES.iter().find(|(symbol, _)| rest.starts_with(symbol))?;
            if stressed && flite_rs::phoneset::feature(phone, "vc") == "+" {
                result.push(format!("{phone}1"));
                stressed = false;
            } else {
                result.push(phone.into());
            }
            rest = &rest[symbol.len()..];
        }
    }
    if result.len() == 1 {
        return None;
    }
    result.push("pau".into());
    Some(result.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguish_the_two_vowels_in_bass() {
        assert_eq!(phones("/beɪs/").as_deref(), Some("pau b ey s pau"));
        assert_eq!(phones("/bæs/").as_deref(), Some("pau b ae s pau"));
        assert_eq!(phones("[ˈd͡ʒʌmp]").as_deref(), Some("pau jh ah1 m p pau"));
        assert_eq!(phones("/b?æs/"), None);
    }
}
