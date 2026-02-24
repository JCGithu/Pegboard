//! Pattern detection for filenames (e.g. "01 - Song Title" → tokens).

use regex::Regex;
use std::sync::OnceLock;

macro_rules! push_break_if_matched {
    ($pattern:expr, $byte:expr, $continue:expr) => {
        match $byte as char {
            '.' => {
                $pattern.push(PatternToken::BreakDot);
                if $continue {
                    continue;
                }
            }
            '-' => {
                $pattern.push(PatternToken::BreakDash);
                if $continue {
                    continue;
                }
            }
            '/' => {
                $pattern.push(PatternToken::BreakSlash);
                if $continue {
                    continue;
                }
            }
            '_' => {
                $pattern.push(PatternToken::BreakUnderscore);
                if $continue {
                    continue;
                }
            }
            _ => {}
        }
    };
}

#[derive(Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum PatternToken {
    Word(String),
    Number(String),
    BreakDot,
    BreakDash,
    BreakSlash,
    BreakUnderscore,
}

static PATTERN_REGEX: OnceLock<Regex> = OnceLock::new();

fn get_pattern_regex() -> &'static Regex {
    PATTERN_REGEX
        .get_or_init(|| Regex::new(r"[\p{L}\p{N}\[\]()'－_&$#!?@*+=:,;~]+\.?|[.\-/\\_]+").unwrap())
}

pub fn detect_pattern(input: &str) -> Vec<PatternToken> {
    let mut pattern: Vec<PatternToken> = Vec::new();

    for mat in get_pattern_regex().find_iter(input) {
        let matched_str = mat.as_str();
        push_break_if_matched!(pattern, matched_str.as_bytes()[0] as char, true);

        let mut is_all_digits = true;
        for (i, c) in matched_str.chars().enumerate() {
            if !c.is_ascii_digit() {
                if c == '.' && i == matched_str.chars().count() - 1 {
                    continue;
                }
                is_all_digits = false;
                break;
            }
        }
        if is_all_digits {
            pattern.push(PatternToken::Number(
                matched_str.to_string().replace('.', ""),
            ));
        } else {
            match pattern.last_mut() {
                Some(PatternToken::Word(s)) => {
                    s.push(' ');
                    s.push_str(matched_str);
                }
                _ => {
                    pattern.push(PatternToken::Word(matched_str.to_string()));
                }
            }
        }
    }

    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print_pattern(input: &str, pattern: &[PatternToken]) {
        println!("\nPattern for: '{}'", input);
        println!("Result:");
        for token in pattern {
            match token {
                PatternToken::Word(s) => println!("  Word: {}", s),
                PatternToken::Number(s) => println!("  Number: {}", s),
                PatternToken::BreakDot => println!("  BreakDot: ."),
                PatternToken::BreakDash => println!("  BreakDash: -"),
                PatternToken::BreakSlash => println!("  BreakSlash: /"),
                PatternToken::BreakUnderscore => println!("  BreakUnderscore: _"),
            }
        }
    }

    #[test]
    fn test_patterns() {
        let test_cases: Vec<(&str, Vec<PatternToken>)> = vec![
            (
                "01 02 03",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Number("02".to_string()),
                    PatternToken::Number("03".to_string()),
                ],
            ),
            (
                "01 Rubber Bullets",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("Rubber Bullets".to_string()),
                ],
            ),
            (
                "Men I Trust - Men I Trust - 01-01 A Cycle (feat. Odile)",
                vec![
                    PatternToken::Word("Men I Trust".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Word("Men I Trust".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("01".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("A Cycle (feat. Odile)".to_string()),
                ],
            ),
            (
                "2-05 Stay",
                vec![
                    PatternToken::Number("2".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("05".to_string()),
                    PatternToken::Word("Stay".to_string()),
                ],
            ),
            (
                "1-03 Here With Me [Lukas Burton Mix]",
                vec![
                    PatternToken::Number("1".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("03".to_string()),
                    PatternToken::Word("Here With Me [Lukas Burton Mix]".to_string()),
                ],
            ),
            (
                "Adele - 21 - 01 Rolling In The Deep",
                vec![
                    PatternToken::Word("Adele".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("21".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("Rolling In The Deep".to_string()),
                ],
            ),
            (
                "Artist Name - Album Name - 01 Song Title",
                vec![
                    PatternToken::Word("Artist Name".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Word("Album Name".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("Song Title".to_string()),
                ],
            ),
            (
                "01. Song Title",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("Song Title".to_string()),
                ],
            ),
            (
                "01 Mr. Blue Sky",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("Mr. Blue Sky".to_string()),
                ],
            ),
            (
                "2-03 Axel F.",
                vec![
                    PatternToken::Number("2".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("03".to_string()),
                    PatternToken::Word("Axel F.".to_string()),
                ],
            ),
            (
                "3-06 Love potion No. 9",
                vec![
                    PatternToken::Number("3".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("06".to_string()),
                    PatternToken::Word("Love potion No.".to_string()),
                    PatternToken::Number("9".to_string()),
                ],
            ),
            (
                "03 St. Elsewhere",
                vec![
                    PatternToken::Number("03".to_string()),
                    PatternToken::Word("St. Elsewhere".to_string()),
                ],
            ),
            (
                "01 P.F. Sloan",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("P. F. Sloan".to_string()),
                ],
            ),
            (
                "02 Déja Vu (Feat. K-OS)",
                vec![
                    PatternToken::Number("02".to_string()),
                    PatternToken::Word("Déja Vu (Feat. K".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Word("OS)".to_string()),
                ],
            ),
            (
                "02 Mr. Brightside",
                vec![
                    PatternToken::Number("02".to_string()),
                    PatternToken::Word("Mr. Brightside".to_string()),
                ],
            ),
            (
                "01 Y.M.C.A.",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("Y. M. C. A.".to_string()),
                ],
            ),
            (
                "1. Blue Reef",
                vec![
                    PatternToken::Number("1".to_string()),
                    PatternToken::Word("Blue Reef".to_string()),
                ],
            ),
            (
                "10. 君は1000%（シングル・バージョン）",
                vec![
                    PatternToken::Number("10".to_string()),
                    PatternToken::Word("君は1000 シングル バージョン".to_string()),
                ],
            ),
            (
                "02 - We The People....",
                vec![
                    PatternToken::Number("02".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Word("We The People.".to_string()),
                    PatternToken::BreakDot,
                ],
            ),
            (
                "1. Holy Ghost (Ft. Joe Fox)",
                vec![
                    PatternToken::Number("1".to_string()),
                    PatternToken::Word("Holy Ghost (Ft. Joe Fox)".to_string()),
                ],
            ),
            (
                "10. Max B (Ft.  Joe Fox)",
                vec![
                    PatternToken::Number("10".to_string()),
                    PatternToken::Word("Max B (Ft. Joe Fox)".to_string()),
                ],
            ),
            (
                "1. O LA LA",
                vec![
                    PatternToken::Number("1".to_string()),
                    PatternToken::Word("O LA LA".to_string()),
                ],
            ),
            (
                "2. インスピレーションの夜",
                vec![
                    PatternToken::Number("2".to_string()),
                    PatternToken::Word("インスピレーションの夜".to_string()),
                ],
            ),
            (
                "01. あなたのポ－トレ－ト",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("あなたのポ－トレ－ト".to_string()),
                ],
            ),
            (
                "02. BON VOYAGE",
                vec![
                    PatternToken::Number("02".to_string()),
                    PatternToken::Word("BON VOYAGE".to_string()),
                ],
            ),
            (
                "01. DESIRE -情热-",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("DESIRE".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Word("情热".to_string()),
                    PatternToken::BreakDash,
                ],
            ),
            (
                "02. LA BOHÈME",
                vec![
                    PatternToken::Number("02".to_string()),
                    PatternToken::Word("LA BOHÈME".to_string()),
                ],
            ),
            (
                "1. Habana Express",
                vec![
                    PatternToken::Number("1".to_string()),
                    PatternToken::Word("Habana Express".to_string()),
                ],
            ),
            (
                "10. 出航 Sasurai",
                vec![
                    PatternToken::Number("10".to_string()),
                    PatternToken::Word("出航 Sasurai".to_string()),
                ],
            ),
            (
                "04 Hall & Oates _ I Can_t Go For That",
                vec![
                    PatternToken::Number("04".to_string()),
                    PatternToken::Word("Hall & Oates".to_string()),
                    PatternToken::BreakUnderscore,
                    PatternToken::Word("I Can_t Go For That".to_string()),
                ],
            ),
            (
                "01. 내맘에 놀러와",
                vec![
                    PatternToken::Number("01".to_string()),
                    PatternToken::Word("내맘에 놀러와".to_string()),
                ],
            ),
            (
                "02. 시간이 빼앗아",
                vec![
                    PatternToken::Number("02".to_string()),
                    PatternToken::Word("시간이 빼앗아".to_string()),
                ],
            ),
            (
                "1. CAT'S EYE",
                vec![
                    PatternToken::Number("1".to_string()),
                    PatternToken::Word("CAT'S EYE".to_string()),
                ],
            ),
            (
                "10. GOOD-NIGHT FOR YOU",
                vec![
                    PatternToken::Number("10".to_string()),
                    PatternToken::Word("GOOD".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Word("NIGHT FOR YOU".to_string()),
                ],
            ),
            (
                "1-08 Ain_t No Stoppin_ Us Now",
                vec![
                    PatternToken::Number("1".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("08".to_string()),
                    PatternToken::Word("Ain_t No Stoppin_ Us Now".to_string()),
                ],
            ),
            (
                "3-03 Evelyn King _ Shame",
                vec![
                    PatternToken::Number("3".to_string()),
                    PatternToken::BreakDash,
                    PatternToken::Number("03".to_string()),
                    PatternToken::Word("Evelyn King".to_string()),
                    PatternToken::BreakUnderscore,
                    PatternToken::Word("Shame".to_string()),
                ],
            ),
        ];

        let mut passed = 0;
        let mut failed = 0;

        for (input, expected) in &test_cases {
            let actual = detect_pattern(input);

            if actual == *expected {
                passed += 1;
            } else {
                failed += 1;
                println!("✗ FAIL: '{}'", input);
                println!("Actual:");
                print_pattern(input, &actual);
                println!("Expected:");
                print_pattern(input, expected);
                println!();
            }
        }

        println!("Passed: {}, Failed: {}", passed, failed);

        if failed > 0 {
            panic!("{} test(s) failed", failed);
        }
    }
}
