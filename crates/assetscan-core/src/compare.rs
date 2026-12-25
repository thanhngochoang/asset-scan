//! Name folding used for sorting and for recognising patches across runs.

const HALF_WIDTH: &str = "｡｢｣､･ｦｧｨｩｪｫｬｭｮｯｰｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜﾝﾞﾟ";
const FULL_WIDTH: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン゛゜";
const VOICED_BASE: &str = "ウカキクケコサシスセソタチツテトハヒフヘホ";
const VOICED: &str = "ヴガギグゲゴザジズゼゾダヂヅデドバビブベボ";
const SEMI_VOICED_BASE: &str = "ハヒフヘホ";
const SEMI_VOICED: &str = "パピプペポ";

fn translate(c: char, from: &str, to: &str) -> Option<char> {
    let index = from.chars().position(|candidate| candidate == c)?;
    to.chars().nth(index)
}

fn katakana_to_hiragana(c: char) -> char {
    match c {
        'ァ'..='ヶ' | 'ヽ' | 'ヾ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    }
}

/// Lower-cases a name, widens half-width kana and folds katakana to hiragana.
pub fn fold(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut chars = lower.chars().peekable();
    let mut folded = String::with_capacity(lower.len());
    while let Some(c) = chars.next() {
        let mut wide = c;
        if let Some(full) = translate(c, HALF_WIDTH, FULL_WIDTH) {
            wide = full;
            let marked = match chars.peek() {
                Some('ﾞ') => translate(full, VOICED_BASE, VOICED),
                Some('ﾟ') => translate(full, SEMI_VOICED_BASE, SEMI_VOICED),
                _ => None,
            };
            if let Some(marked) = marked {
                chars.next();
                wide = marked;
            }
        }
        folded.push(katakana_to_hiragana(wide));
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_line_up() {
        for (from, to) in [
            (HALF_WIDTH, FULL_WIDTH),
            (VOICED_BASE, VOICED),
            (SEMI_VOICED_BASE, SEMI_VOICED),
        ] {
            assert_eq!(from.chars().count(), to.chars().count());
        }
    }

    #[test]
    fn half_and_full_width_kana_compare_equal() {
        assert_eq!(fold("ｳｲﾙｽﾊﾞｽﾀｰ"), fold("ウイルスバスター"));
        assert_eq!(fold("ﾌﾟﾘﾝﾀ"), "ぷりんた");
    }

    #[test]
    fn case_is_ignored() {
        assert_eq!(fold("dbForge Studio"), "dbforge studio");
    }
}
