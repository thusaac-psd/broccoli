use rand::Rng;

const CHARSET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!@#$%^&*";

/// The letters and digits of `CHARSET`, which a password starts with: the
/// credentials file an import hands back writes each password exactly, and a
/// spreadsheet runs a cell that starts with `@` as a formula.
const FIRST_CHARSET: &[u8] = CHARSET.split_at(62).0;

pub fn generate_password(length: usize) -> String {
    password_from(&mut rand::rng(), length)
}

fn password_from(rng: &mut impl Rng, length: usize) -> String {
    (0..length)
        .map(|position| {
            let set = if position == 0 {
                FIRST_CHARSET
            } else {
                CHARSET
            };
            set[rng.random_range(0..set.len())] as char
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A generator that answers one value every time, so a sweep of values
    /// reaches every index of the character set in turn.
    struct Constant(u64);

    impl rand::RngCore for Constant {
        fn next_u32(&mut self) -> u32 {
            (self.0 >> 32) as u32
        }
        fn next_u64(&mut self) -> u64 {
            self.0
        }
        fn fill_bytes(&mut self, dest: &mut [u8]) {
            dest.fill((self.0 >> 56) as u8);
        }
    }

    /// The credentials file an import hands back opens in a spreadsheet,
    /// which runs a cell that starts with `=`, `+`, `-` or `@` as a formula.
    /// The file writes a password exactly, so a generated one never starts
    /// with one of them.
    #[test]
    fn a_generated_password_never_starts_like_a_spreadsheet_formula() {
        let mut first_chars = std::collections::BTreeSet::new();
        for step in 0..1000u64 {
            let password = password_from(&mut Constant(u64::MAX / 1000 * step), 16);
            assert_eq!(password.len(), 16);
            assert!(
                !password.starts_with(['=', '+', '-', '@', '\t', '\r']),
                "{password}"
            );
            first_chars.insert(password.chars().next().unwrap());
        }
        assert!(first_chars.iter().all(char::is_ascii_alphanumeric));
        assert_eq!(
            first_chars.len(),
            62,
            "a password may start with any letter or digit"
        );
    }
}
