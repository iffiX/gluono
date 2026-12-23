//! SigV4, the signature of an S3 request: in its `Authorization` header, or
//! in the query of a signed address.

use std::fmt::Write;
use std::time::{Duration, SystemTime};

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::backends::s3_date::amz_stamps;
use crate::config::Secret;
use crate::constants::{S3_SIGNING_ALGORITHM, S3_SIGNING_SERVICE};

/// Returns the text with every byte but `A-Z a-z 0-9 - . _ ~` written as
/// `%XX`, and `/` kept in a path.
pub fn uri_encode(text: &str, is_path: bool) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        let is_kept =
            byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || (is_path && byte == b'/');
        if is_kept {
            encoded.push(char::from(byte));
        } else {
            // Writing to a String does not fail.
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// Returns the SHA-256 of the bytes in lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Returns bytes as lowercase hex.
fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a String does not fail.
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Returns the HMAC-SHA256 of the data under the key.
fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    // HMAC takes a key of any length.
    match Hmac::<Sha256>::new_from_slice(key) {
        Ok(mut mac) => {
            mac.update(data);
            mac.finalize().into_bytes().to_vec()
        }
        Err(_) => Vec::new(),
    }
}

/// The parts of a request a signature covers.
#[derive(Debug, Clone, Copy)]
pub struct S3SignedParts<'a> {
    /// The method, as `GET`.
    pub method: &'a str,
    /// The `Host` header: the host, and its port when it is not the
    /// scheme's.
    pub host: &'a str,
    /// The path, encoded with [`uri_encode`].
    pub path: &'a str,
    /// The query's names and values, not encoded.
    pub query: &'a [(String, String)],
    /// The headers signed besides `host` and `x-amz-date`.
    pub headers: &'a [(&'a str, String)],
    /// The body's SHA-256 in hex, or `UNSIGNED-PAYLOAD`.
    pub payload_hash: &'a str,
}

/// The headers that sign a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3HeaderSignature {
    /// The value of `x-amz-date`.
    pub amz_date: String,
    /// The value of `Authorization`.
    pub authorization: String,
}

/// The signer of a storage's requests, for one key and one region.
#[derive(Debug, Clone)]
pub struct S3Signer {
    key_id: String,
    secret: Secret,
    region: String,
}

impl S3Signer {
    /// Returns the signer of a key for a region.
    pub fn new(key_id: &str, secret: &Secret, region: &str) -> Self {
        Self {
            key_id: key_id.to_owned(),
            secret: secret.clone(),
            region: region.to_owned(),
        }
    }

    /// Returns the headers that sign a request at a moment.
    pub fn sign_headers(&self, parts: &S3SignedParts<'_>, time: SystemTime) -> S3HeaderSignature {
        let (date, amz_date) = amz_stamps(time);
        let mut headers: Vec<(String, String)> = parts
            .headers
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        headers.push(("host".to_owned(), parts.host.to_owned()));
        headers.push(("x-amz-date".to_owned(), amz_date.clone()));
        headers.sort();
        let signed_headers = signed_header_names(&headers);
        let query = canonical_query(parts.query.iter().map(|(n, v)| (n.as_str(), v.as_str())));
        let signature = self.signature(parts, &query, &headers, &date, &amz_date);
        let authorization = format!(
            "{S3_SIGNING_ALGORITHM} Credential={}/{},SignedHeaders={signed_headers},Signature={signature}",
            self.key_id,
            self.scope(&date)
        );
        S3HeaderSignature {
            amz_date,
            authorization,
        }
    }

    /// Returns the query of a signed address: the request's query and the
    /// signature's parameters, encoded. Only `host` is signed.
    pub fn sign_query(
        &self,
        parts: &S3SignedParts<'_>,
        time: SystemTime,
        lifetime: Duration,
    ) -> String {
        let (date, amz_date) = amz_stamps(time);
        let credential = format!("{}/{}", self.key_id, self.scope(&date));
        let expires = lifetime.as_secs().to_string();
        let mut query: Vec<(&str, &str)> = parts
            .query
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        query.extend([
            ("X-Amz-Algorithm", S3_SIGNING_ALGORITHM),
            ("X-Amz-Credential", credential.as_str()),
            ("X-Amz-Date", amz_date.as_str()),
            ("X-Amz-Expires", expires.as_str()),
            ("X-Amz-SignedHeaders", "host"),
        ]);
        let canonical = canonical_query(query.into_iter());
        let headers = [("host".to_owned(), parts.host.to_owned())];
        let signature = self.signature(parts, &canonical, &headers, &date, &amz_date);
        format!("{canonical}&X-Amz-Signature={signature}")
    }

    /// Returns `<date>/<region>/s3/aws4_request`.
    fn scope(&self, date: &str) -> String {
        format!("{date}/{}/{S3_SIGNING_SERVICE}/aws4_request", self.region)
    }

    /// Returns the signature of the canonical request in hex.
    ///
    /// # Arguments
    ///
    /// * `query` - The canonical query.
    /// * `headers` - The signed headers, lowercase and sorted by name.
    fn signature(
        &self,
        parts: &S3SignedParts<'_>,
        query: &str,
        headers: &[(String, String)],
        date: &str,
        amz_date: &str,
    ) -> String {
        let mut canonical_headers = String::new();
        for (name, value) in headers {
            canonical_headers.push_str(name);
            canonical_headers.push(':');
            canonical_headers.push_str(value);
            canonical_headers.push('\n');
        }
        let canonical_request = format!(
            "{}\n{}\n{query}\n{canonical_headers}\n{}\n{}",
            parts.method,
            parts.path,
            signed_header_names(headers),
            parts.payload_hash
        );
        let string_to_sign = format!(
            "{S3_SIGNING_ALGORITHM}\n{amz_date}\n{}\n{}",
            self.scope(date),
            sha256_hex(canonical_request.as_bytes())
        );
        let date_key = hmac_sha256(
            format!("AWS4{}", self.secret.expose()).as_bytes(),
            date.as_bytes(),
        );
        let region_key = hmac_sha256(&date_key, self.region.as_bytes());
        let service_key = hmac_sha256(&region_key, S3_SIGNING_SERVICE.as_bytes());
        let signing_key = hmac_sha256(&service_key, b"aws4_request");
        hex(&hmac_sha256(&signing_key, string_to_sign.as_bytes()))
    }
}

/// Returns the names of the headers joined by `;`.
fn signed_header_names(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";")
}

/// Returns the query's names and values encoded, sorted, and joined as
/// `a=1&b=2`.
fn canonical_query<'a>(query: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut pairs: Vec<(String, String)> = query
        .map(|(name, value)| (uri_encode(name, false), uri_encode(value, false)))
        .collect();
    pairs.sort();
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;
    use crate::constants::{S3_EMPTY_PAYLOAD_SHA256, S3_UNSIGNED_PAYLOAD};

    // The example key of the AWS documentation's SigV4 examples, in
    // "Signature Calculations for the Authorization Header" and
    // "Authenticating Requests: Using Query Parameters".
    const EXAMPLE_KEY_ID: &str = "AKIAIOSFODNN7EXAMPLE";
    const EXAMPLE_SECRET: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"; // gitleaks:allow
    const EXAMPLE_HOST: &str = "examplebucket.s3.amazonaws.com";

    fn example_signer() -> S3Signer {
        S3Signer::new(
            EXAMPLE_KEY_ID,
            &Secret::new(EXAMPLE_SECRET.to_owned()),
            "us-east-1",
        )
    }

    /// Fri, 24 May 2013 00:00:00 GMT.
    fn example_time() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_369_353_600)
    }

    fn authorization(signed_headers: &str, signature: &str) -> String {
        format!(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,SignedHeaders={signed_headers},Signature={signature}"
        )
    }

    #[test]
    fn the_get_object_example_signs_as_published() {
        let headers = [
            ("Range", "bytes=0-9".to_owned()),
            ("x-amz-content-sha256", S3_EMPTY_PAYLOAD_SHA256.to_owned()),
        ];
        let signature = example_signer().sign_headers(
            &S3SignedParts {
                method: "GET",
                host: EXAMPLE_HOST,
                path: "/test.txt",
                query: &[],
                headers: &headers,
                payload_hash: S3_EMPTY_PAYLOAD_SHA256,
            },
            example_time(),
        );
        assert_eq!(signature.amz_date, "20130524T000000Z");
        assert_eq!(
            signature.authorization,
            authorization(
                "host;range;x-amz-content-sha256;x-amz-date",
                "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
            )
        );
    }

    #[test]
    fn the_put_object_example_signs_as_published() {
        let payload_hash = sha256_hex(b"Welcome to Amazon S3.");
        assert_eq!(
            payload_hash,
            "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072"
        );
        let headers = [
            ("Date", "Fri, 24 May 2013 00:00:00 GMT".to_owned()),
            ("x-amz-storage-class", "REDUCED_REDUNDANCY".to_owned()),
            ("x-amz-content-sha256", payload_hash.clone()),
        ];
        let path = format!("/{}", uri_encode("test$file.text", true));
        assert_eq!(path, "/test%24file.text");
        let signature = example_signer().sign_headers(
            &S3SignedParts {
                method: "PUT",
                host: EXAMPLE_HOST,
                path: &path,
                query: &[],
                headers: &headers,
                payload_hash: &payload_hash,
            },
            example_time(),
        );
        assert_eq!(
            signature.authorization,
            authorization(
                "date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class",
                "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
            )
        );
    }

    #[test]
    fn the_lifecycle_example_signs_a_name_without_a_value() {
        let headers = [("x-amz-content-sha256", S3_EMPTY_PAYLOAD_SHA256.to_owned())];
        let signature = example_signer().sign_headers(
            &S3SignedParts {
                method: "GET",
                host: EXAMPLE_HOST,
                path: "/",
                query: &[("lifecycle".to_owned(), String::new())],
                headers: &headers,
                payload_hash: S3_EMPTY_PAYLOAD_SHA256,
            },
            example_time(),
        );
        assert_eq!(
            signature.authorization,
            authorization(
                "host;x-amz-content-sha256;x-amz-date",
                "fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543"
            )
        );
    }

    #[test]
    fn the_list_objects_example_sorts_its_query() {
        let headers = [("x-amz-content-sha256", S3_EMPTY_PAYLOAD_SHA256.to_owned())];
        let signature = example_signer().sign_headers(
            &S3SignedParts {
                method: "GET",
                host: EXAMPLE_HOST,
                path: "/",
                query: &[
                    ("prefix".to_owned(), "J".to_owned()),
                    ("max-keys".to_owned(), "2".to_owned()),
                ],
                headers: &headers,
                payload_hash: S3_EMPTY_PAYLOAD_SHA256,
            },
            example_time(),
        );
        assert_eq!(
            signature.authorization,
            authorization(
                "host;x-amz-content-sha256;x-amz-date",
                "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
            )
        );
    }

    #[test]
    fn the_presigned_example_signs_as_published() {
        let query = example_signer().sign_query(
            &S3SignedParts {
                method: "GET",
                host: EXAMPLE_HOST,
                path: "/test.txt",
                query: &[],
                headers: &[],
                payload_hash: S3_UNSIGNED_PAYLOAD,
            },
            example_time(),
            Duration::from_secs(86_400),
        );
        assert_eq!(
            query,
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }

    #[test]
    fn a_key_is_encoded_byte_by_byte() {
        assert_eq!(uri_encode("a b/c+d~é", true), "a%20b/c%2Bd~%C3%A9");
        assert_eq!(uri_encode("a/b=c&d", false), "a%2Fb%3Dc%26d");
    }

    #[test]
    fn no_secret_appears_in_a_debug() {
        let text = format!("{:?}", example_signer());
        assert!(!text.contains(EXAMPLE_SECRET), "{text}");
    }
}
