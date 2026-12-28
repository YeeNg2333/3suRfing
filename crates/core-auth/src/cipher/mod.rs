mod aes_double;
mod keys;
mod tea_triple;
mod zsm;

use md5::{Digest, Md5};
use thiserror::Error;

pub use keys::MACOS_ALGO_IDS;
pub use zsm::extract_algo_id_from_zsm;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CipherError {
    #[error("unsupported Algo-ID: {0}")]
    UnsupportedAlgoId(String),
    #[error("invalid hex ciphertext")]
    InvalidHex,
    #[error("invalid ciphertext length")]
    InvalidCiphertextLength,
    #[error("decrypted payload is not valid UTF-8")]
    InvalidUtf8,
    #[error("invalid ZSM response")]
    InvalidZsm,
}

#[derive(Debug, Clone, Copy)]
pub enum Cipher {
    DoubleAesCbc {
        key: &'static [u8; 32],
        iv: &'static [u8; 16],
    },
    DoubleAesEcb {
        key: &'static [u8; 32],
    },
    TripleTeaEcb {
        key: &'static [u8; 48],
    },
}

impl Cipher {
    /// Resolve a macOS channel (`chn = 5`) cipher by `Algo-ID` (case-insensitive).
    pub fn from_algo_id(algo_id: &str) -> Result<Self, CipherError> {
        let upper = algo_id.to_ascii_uppercase();
        match upper.as_str() {
            "634D7C6F-581F-47CC-959C-D9265EDAB9B4" => Ok(Self::DoubleAesEcb {
                key: &keys::KEY_634D7C6F,
            }),
            "7781847B-446E-4CF7-A418-79989EFA1B00" => Ok(Self::TripleTeaEcb {
                key: &keys::KEY_7781847B,
            }),
            "E366503B-B6E5-40A5-BCE1-39001D18D90E" => Ok(Self::DoubleAesCbc {
                key: &keys::KEY_E366503B,
                iv: &keys::IV_E366503B,
            }),
            "E7BE4937-4069-4096-9437-B2B9C1AE9021" => Ok(Self::TripleTeaEcb {
                key: &keys::KEY_E7BE4937,
            }),
            "064C7B38-20B9-4CE4-9760-66822A3BF0E7" => Ok(Self::DoubleAesEcb {
                key: &keys::KEY_064C7B38,
            }),
            "AED79B90-C27B-4D4F-8E53-C522FA955CFE" => Ok(Self::DoubleAesCbc {
                key: &keys::KEY_AED79B90,
                iv: &keys::IV_AED79B90,
            }),
            _ => Err(CipherError::UnsupportedAlgoId(upper)),
        }
    }

    pub fn encrypt(&self, plaintext: &str) -> String {
        let ct = match self {
            Self::DoubleAesCbc { key, iv } => {
                aes_double::encrypt_double_cbc(key, iv, plaintext.as_bytes())
            }
            Self::DoubleAesEcb { key } => aes_double::encrypt_double_ecb(key, plaintext.as_bytes()),
            Self::TripleTeaEcb { key } => tea_triple::encrypt_triple_ecb(key, plaintext.as_bytes()),
        };
        hex::encode_upper(ct)
    }

    pub fn decrypt(&self, hex_ct: &str) -> Result<String, CipherError> {
        let raw = hex::decode(hex_ct).map_err(|_| CipherError::InvalidHex)?;
        let pt = match self {
            Self::DoubleAesCbc { key, .. } => aes_double::decrypt_double_cbc(key, &raw)?,
            Self::DoubleAesEcb { key } => aes_double::decrypt_double_ecb(key, &raw)?,
            Self::TripleTeaEcb { key } => tea_triple::decrypt_triple_ecb(key, &raw)?,
        };
        String::from_utf8(pt).map_err(|_| CipherError::InvalidUtf8)
    }
}

/// Compute lowercase hex MD5 digest for the `CDC-Checksum` header.
pub fn cdc_checksum(data: &str) -> String {
    let digest = Md5::digest(data.as_bytes());
    hex::encode(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_XML: &str = concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
        "<request>\n",
        "    <user-agent>CCTP/macdy/5019</user-agent>\n",
        "    <userid>student01</userid>\n",
        "    <passwd>p@ss&amp;&lt;&gt;&quot;&apos;</passwd>\n",
        "</request>\n",
    );

    #[test]
    fn round_trip_all_macos_algo_ids() {
        let cases = [
            SAMPLE_XML,
            "",
            "a&b<c>d\"e'f 中文密码!",
            "0123456789abcdef", // exact 16-byte block boundary
            "01234567",         // exact 8-byte block boundary
        ];

        for algo_id in MACOS_ALGO_IDS {
            let cipher = Cipher::from_algo_id(algo_id).expect("supported macOS algo id");
            let lower_cipher =
                Cipher::from_algo_id(&algo_id.to_ascii_lowercase()).expect("case-insensitive");
            for &plain in &cases {
                let enc = cipher.encrypt(plain);
                assert!(!enc.is_empty());
                assert!(
                    enc.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
                );
                let dec = lower_cipher.decrypt(&enc).expect("decrypt round-trip");
                assert_eq!(dec, plain, "mismatch for {algo_id} on {plain:?}");
            }
        }
    }

    #[test]
    fn wrong_cipher_decrypt_fails_or_differs() {
        let cbc = Cipher::from_algo_id("E366503B-B6E5-40A5-BCE1-39001D18D90E").unwrap();
        let ecb = Cipher::from_algo_id("634D7C6F-581F-47CC-959C-D9265EDAB9B4").unwrap();
        let tea = Cipher::from_algo_id("7781847B-446E-4CF7-A418-79989EFA1B00").unwrap();

        let ct = cbc.encrypt(SAMPLE_XML);
        assert_ne!(ecb.decrypt(&ct).ok().as_deref(), Some(SAMPLE_XML));
        assert_ne!(tea.decrypt(&ct).ok().as_deref(), Some(SAMPLE_XML));
    }

    #[test]
    fn invalid_inputs_return_errors() {
        assert_eq!(
            Cipher::from_algo_id("00000000-0000-0000-0000-000000000000").unwrap_err(),
            CipherError::UnsupportedAlgoId("00000000-0000-0000-0000-000000000000".into())
        );

        let cbc = Cipher::from_algo_id("E366503B-B6E5-40A5-BCE1-39001D18D90E").unwrap();
        let ecb = Cipher::from_algo_id("634D7C6F-581F-47CC-959C-D9265EDAB9B4").unwrap();
        let tea = Cipher::from_algo_id("7781847B-446E-4CF7-A418-79989EFA1B00").unwrap();

        assert_eq!(cbc.decrypt("abc"), Err(CipherError::InvalidHex));
        assert_eq!(cbc.decrypt("zz"), Err(CipherError::InvalidHex));
        assert_eq!(
            cbc.decrypt(&"00".repeat(16)),
            Err(CipherError::InvalidCiphertextLength)
        );
        assert_eq!(
            cbc.decrypt(&"00".repeat(33)),
            Err(CipherError::InvalidCiphertextLength)
        );
        assert_eq!(
            ecb.decrypt(&"00".repeat(8)),
            Err(CipherError::InvalidCiphertextLength)
        );
        assert_eq!(
            tea.decrypt(&"00".repeat(7)),
            Err(CipherError::InvalidCiphertextLength)
        );
    }

    #[test]
    fn zsm_extracts_uuid_from_pascal_strings_and_fallback() {
        let uuid_lower = b"e366503b-b6e5-40a5-bce1-39001d18d90e";
        let expected = "E366503B-B6E5-40A5-BCE1-39001D18D90E";

        // str2 holds UUID
        let mut zsm2 = Vec::from(&b"001"[..]);
        zsm2.push(4);
        zsm2.extend_from_slice(b"meta");
        zsm2.push(36);
        zsm2.extend_from_slice(uuid_lower);
        assert_eq!(extract_algo_id_from_zsm(&zsm2).unwrap(), expected);

        // str1 holds UUID
        let mut zsm1 = Vec::from(&b"001"[..]);
        zsm1.push(36);
        zsm1.extend_from_slice(uuid_lower);
        zsm1.push(2);
        zsm1.extend_from_slice(b"ok");
        assert_eq!(extract_algo_id_from_zsm(&zsm1).unwrap(), expected);

        // Trailing UUID fallback with CRLF
        let mut fallback = b"001rawpayload".to_vec();
        fallback.extend_from_slice(uuid_lower);
        fallback.extend_from_slice(b"\r\n\0");
        assert_eq!(extract_algo_id_from_zsm(&fallback).unwrap(), expected);

        // Invalid ZSM
        assert_eq!(
            extract_algo_id_from_zsm(b"001"),
            Err(CipherError::InvalidZsm)
        );
        assert_eq!(
            extract_algo_id_from_zsm(b"001\x03abc\x02xy"),
            Err(CipherError::InvalidZsm)
        );
    }

    #[test]
    fn cdc_checksum_matches_rfc1321_vectors() {
        assert_eq!(cdc_checksum(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(cdc_checksum("abc"), "900150983cd24fb0d6963f7d28e17f72");
    }
}
