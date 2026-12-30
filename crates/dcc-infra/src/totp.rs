//! The six digits of an authenticator app (RFC 6238), made from the key a
//! site shows beside its QR code, or from the QR code's own `otpauth://`
//! address. Used to sign a project's test account in (`test_accounts`).

use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

/// A key read and checked; it says nothing of itself when printed.
pub struct TotpKey {
    secret: Zeroizing<Vec<u8>>,
    algorithm: Algorithm,
    digits: u32,
    period: u64,
}

impl std::fmt::Debug for TotpKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TotpKey([REDACTED])")
    }
}

const INVALID: &str = "the authenticator key is not valid";

/// Base32 with no padding, as sites write it: spaces, dashes and lower case
/// are the person's typing.
fn base32(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut out = Zeroizing::new(Vec::new());
    let (mut held, mut bits) = (0u32, 0u32);
    for one in text.trim_end_matches('=').chars() {
        if one.is_whitespace() || one == '-' {
            continue;
        }
        let value = match one.to_ascii_uppercase() {
            letter @ 'A'..='Z' => letter as u32 - 'A' as u32,
            digit @ '2'..='7' => digit as u32 - '2' as u32 + 26,
            _ => return None,
        };
        held = (held << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

impl TotpKey {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let mut key = Self {
            secret: Zeroizing::default(),
            algorithm: Algorithm::Sha1,
            digits: 6,
            period: 30,
        };
        if !text.to_ascii_lowercase().starts_with("otpauth://") {
            key.secret = base32(text).ok_or(INVALID)?;
            return Ok(key);
        }
        let address = url::Url::parse(text).map_err(|_| INVALID)?;
        if address.host_str() != Some("totp") {
            return Err(INVALID.into());
        }
        for (name, value) in address.query_pairs() {
            match name.as_ref() {
                "secret" => key.secret = base32(&value).ok_or(INVALID)?,
                "algorithm" => {
                    key.algorithm = match value.to_ascii_uppercase().as_str() {
                        "SHA1" => Algorithm::Sha1,
                        "SHA256" => Algorithm::Sha256,
                        "SHA512" => Algorithm::Sha512,
                        _ => return Err(INVALID.into()),
                    }
                }
                "digits" => {
                    key.digits = value
                        .parse()
                        .ok()
                        .filter(|digits| (6..=8).contains(digits))
                        .ok_or(INVALID)?
                }
                "period" => {
                    key.period = value
                        .parse()
                        .ok()
                        .filter(|period| (10..=120).contains(period))
                        .ok_or(INVALID)?
                }
                _ => {}
            }
        }
        if key.secret.is_empty() {
            return Err(INVALID.into());
        }
        Ok(key)
    }

    /// Which code it is at `unix` seconds: sites take each one only once.
    pub fn counter(&self, unix: u64) -> u64 {
        unix / self.period
    }

    /// How long until the next code.
    pub fn seconds_left(&self, unix: u64) -> u64 {
        self.period - unix % self.period
    }

    pub fn code(&self, counter: u64) -> Zeroizing<String> {
        let message = counter.to_be_bytes();
        let hash = Zeroizing::new(match self.algorithm {
            Algorithm::Sha1 => sign::<Hmac<Sha1>>(&self.secret, &message),
            Algorithm::Sha256 => sign::<Hmac<Sha256>>(&self.secret, &message),
            Algorithm::Sha512 => sign::<Hmac<Sha512>>(&self.secret, &message),
        });
        let at = usize::from(hash[hash.len() - 1] & 0x0f);
        let number = u32::from_be_bytes([hash[at] & 0x7f, hash[at + 1], hash[at + 2], hash[at + 3]]);
        let digits = self.digits as usize;
        Zeroizing::new(format!("{:0digits$}", number % 10u32.pow(self.digits)))
    }
}

fn sign<M: Mac + hmac::digest::KeyInit>(secret: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = <M as Mac>::new_from_slice(secret).expect("HMAC takes a key of any size");
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "12345678901234567890", the RFC's own key.
    const RFC: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn the_codes_are_the_rfcs() {
        let eight = format!("otpauth://totp/Loja:ana?secret={RFC}&digits=8&issuer=Loja");
        let key = TotpKey::parse(&eight).unwrap();
        for (at, code) in [
            (59, "94287082"),
            (1_111_111_109, "07081804"),
            (1_234_567_890, "89005924"),
            (20_000_000_000, "65353130"),
        ] {
            assert_eq!(key.code(key.counter(at)).as_str(), code);
        }
        let six = TotpKey::parse(RFC).unwrap();
        assert_eq!(six.code(six.counter(59)).as_str(), "287082");
        assert_eq!((six.seconds_left(59), six.seconds_left(60)), (1, 30));
        // 32 and 64 bytes of the same digits, as the RFC's errata say.
        let long = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA";
        let wide = TotpKey::parse(&format!(
            "otpauth://totp/x?secret={long}&digits=8&algorithm=SHA256"
        ))
        .unwrap();
        assert_eq!(wide.code(wide.counter(59)).as_str(), "46119246");
    }

    #[test]
    fn a_key_is_read_as_people_paste_it_and_never_printed() {
        let typed = TotpKey::parse(" gezd gnbv-gy3t qojq gezd gnbv gy3t qojq ").unwrap();
        assert_eq!(typed.code(1).as_str(), "287082");
        assert_eq!(format!("{typed:?}"), "TotpKey([REDACTED])");
        for bad in [
            "",
            "123456",
            "ação",
            "otpauth://hotp/x?secret=GEZDGNBV",
            "otpauth://totp/x",
            "otpauth://totp/x?secret=GEZDGNBV&period=0",
            "otpauth://totp/x?secret=GEZDGNBV&digits=40",
        ] {
            assert!(TotpKey::parse(bad).is_err(), "{bad}");
        }
    }
}
