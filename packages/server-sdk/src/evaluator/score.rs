//! The score a program the problem supplies names for a test: a testlib
//! `quitp` or the first line of a CMS manager.

/// How far outside 0 to 1 a score may be by rounding alone. It is above the
/// error of a sum in single precision and far below any score a setter means.
const ROUNDING: f64 = 1e-6;

/// The credit `text` names: the fraction of the test's points, from 0 to 1.
/// Anything else is an error that says so. A larger number is never read as
/// full marks: a program that prints 30 for 30 points out of 100 has another
/// scale in mind, and the problem has to be fixed.
pub fn credit(text: &str) -> Result<f64, String> {
    let text = text.trim();
    let score = text
        .parse::<f64>()
        .ok()
        .filter(|score| score.is_finite())
        .ok_or_else(|| {
            let shown: String = text.chars().take(100).collect();
            format!("'{shown}' is not a valid score: a score is a number from 0 to 1")
        })?;
    if !(-ROUNDING..=1.0 + ROUNDING).contains(&score) {
        return Err(format!(
            "the score {score} is out of range: a score is a fraction of the test's points, \
             from 0 to 1"
        ));
    }
    Ok(score.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::credit;

    #[test]
    fn a_credit_is_a_number_from_0_to_1() {
        for (text, score) in [
            ("0", 0.0),
            (" 0.25\n", 0.25),
            ("1", 1.0),
            ("1.0000001", 1.0),
            ("-0.0000001", 0.0),
        ] {
            assert_eq!(credit(text), Ok(score), "{text:?}");
        }
    }

    #[test]
    fn anything_else_names_the_value_and_the_scale() {
        for text in ["", "abc", "nan", "inf", "30", "1.01", "-1"] {
            let why = credit(text).unwrap_err();
            assert!(
                why.contains(text) && why.contains("from 0 to 1"),
                "{text:?}: {why}"
            );
        }
    }
}
