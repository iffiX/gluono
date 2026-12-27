//! The providers of S3 storages: the fields each takes, how its endpoint
//! is composed from them, its addressing style, its signing region and its
//! console. The sources of each row are in `design/storage/storage.md`.

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::config::S3Address;
use crate::config::UnknownFields;
use crate::constants::S3_DEFAULT_REGION;
use crate::errors::Refusal;

/// Returns the endpoint as `scheme://host[:port]`, or `None` when the text
/// is no `http` or `https` address of a host alone.
pub fn normalize_endpoint(text: &str) -> Option<String> {
    let url = Url::parse(text).ok()?;
    let is_bare = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    is_bare.then(|| url.as_str().trim_end_matches('/').to_owned())
}

/// Returns the address of a bucket, as the window shows it:
/// `<endpoint>/<bucket>` by path, `<scheme>://<bucket>.<host>` by virtual
/// host.
pub fn bucket_address(address: &S3Address) -> String {
    let virtual_host = address
        .endpoint
        .split_once("://")
        .filter(|_| !address.is_path_style);
    match virtual_host {
        Some((scheme, host)) => format!("{scheme}://{}.{host}", address.bucket),
        None => format!("{}/{}", address.endpoint, address.bucket),
    }
}

/// A provider of S3 storages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum S3Provider {
    /// Cloudflare R2.
    #[serde(rename = "r2")]
    R2,
    /// Amazon S3.
    #[serde(rename = "aws")]
    Aws,
    /// Backblaze B2.
    #[serde(rename = "b2")]
    B2,
    /// Tencent Cloud COS, 腾讯云 COS.
    #[serde(rename = "cos")]
    Cos,
    /// Alibaba Cloud OSS, 阿里云 OSS.
    #[serde(rename = "oss")]
    Oss,
    /// A MinIO server.
    #[serde(rename = "minio")]
    Minio,
    /// Any other service of the S3 API.
    #[serde(rename = "s3")]
    Generic,
}

impl S3Provider {
    /// Every provider, in the order the window lists them.
    pub const ALL: [S3Provider; 7] = [
        S3Provider::R2,
        S3Provider::Aws,
        S3Provider::B2,
        S3Provider::Cos,
        S3Provider::Oss,
        S3Provider::Minio,
        S3Provider::Generic,
    ];

    /// Returns the provider of a key, as `r2`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|provider| provider.facts().key == key)
    }

    /// Returns the provider's facts.
    pub fn facts(self) -> S3ProviderFacts {
        match self {
            Self::R2 => S3ProviderFacts {
                key: "r2",
                name: "Cloudflare R2",
                short_name: "r2",
                fields: &[S3Field::Account, S3Field::Bucket],
                key_id_label: "Access Key ID",
                secret_label: "Secret Access Key",
                console: Some("https://dash.cloudflare.com/?to=/:account/r2/api-tokens"),
            },
            Self::Aws => S3ProviderFacts {
                key: "aws",
                name: "Amazon S3",
                short_name: "s3",
                fields: &[S3Field::Region, S3Field::Bucket],
                key_id_label: "Access Key ID",
                secret_label: "Secret Access Key",
                console: Some("https://console.aws.amazon.com/iam/home#/security_credentials"),
            },
            Self::B2 => S3ProviderFacts {
                key: "b2",
                name: "Backblaze B2",
                short_name: "b2",
                fields: &[S3Field::Region, S3Field::Bucket],
                key_id_label: "keyID",
                secret_label: "applicationKey",
                console: Some("https://secure.backblaze.com/app_keys.htm"),
            },
            Self::Cos => S3ProviderFacts {
                key: "cos",
                name: "腾讯云 COS",
                short_name: "cos",
                fields: &[S3Field::Region, S3Field::Bucket],
                key_id_label: "SecretId",
                secret_label: "SecretKey",
                console: Some("https://console.cloud.tencent.com/cam/capi"),
            },
            Self::Oss => S3ProviderFacts {
                key: "oss",
                name: "阿里云 OSS",
                short_name: "oss",
                fields: &[S3Field::Region, S3Field::Bucket],
                key_id_label: "AccessKey ID",
                secret_label: "AccessKey Secret",
                console: Some("https://ram.console.aliyun.com/manage/ak"),
            },
            Self::Minio => S3ProviderFacts {
                key: "minio",
                name: "MinIO",
                short_name: "minio",
                fields: &[S3Field::Endpoint, S3Field::Bucket],
                key_id_label: "Access Key",
                secret_label: "Secret Key",
                console: None,
            },
            Self::Generic => S3ProviderFacts {
                key: "s3",
                name: "S3",
                short_name: "s3",
                fields: &[S3Field::Endpoint, S3Field::Region, S3Field::Bucket],
                key_id_label: "Access Key ID",
                secret_label: "Secret Access Key",
                console: None,
            },
        }
    }

    /// Returns the address the fields compose.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `storage_field_missing` for a
    /// field the provider needs and was not given, or
    /// `storage_field_invalid` for a field of the wrong shape or one the
    /// provider does not take.
    pub fn address(self, fields: &S3Fields) -> Result<S3Address, Refusal> {
        let wanted = self.facts().fields;
        let given = [
            (S3Field::Account, fields.account.as_deref()),
            (S3Field::Region, fields.region.as_deref()),
            (S3Field::Endpoint, fields.endpoint.as_deref()),
        ];
        for (field, value) in given {
            if value.is_some() && !wanted.contains(&field) {
                return Err(Refusal::storage_field_invalid(field.flag()));
            }
        }
        if fields.is_path_style && self != Self::Generic {
            return Err(Refusal::storage_field_invalid("path-style"));
        }
        let bucket = required(S3Field::Bucket, fields.bucket.as_deref(), is_bucket_name)?;
        let (endpoint, region, is_path_style) = match self {
            Self::R2 => {
                let account = required(S3Field::Account, fields.account.as_deref(), is_label)?;
                let endpoint = format!("https://{account}.r2.cloudflarestorage.com");
                (endpoint, "auto".to_owned(), true)
            }
            Self::Aws => {
                let region = required(S3Field::Region, fields.region.as_deref(), is_label)?;
                (format!("https://s3.{region}.amazonaws.com"), region, false)
            }
            Self::B2 => {
                let region = required(S3Field::Region, fields.region.as_deref(), is_label)?;
                (format!("https://s3.{region}.backblazeb2.com"), region, true)
            }
            Self::Cos => {
                let region = required(S3Field::Region, fields.region.as_deref(), is_label)?;
                (format!("https://cos.{region}.myqcloud.com"), region, false)
            }
            Self::Oss => {
                let region = required(S3Field::Region, fields.region.as_deref(), is_label)?;
                let region = region
                    .strip_prefix("oss-")
                    .map_or(region.clone(), str::to_owned);
                if !is_label(&region) {
                    return Err(Refusal::storage_field_invalid(S3Field::Region.flag()));
                }
                (
                    format!("https://s3.oss-{region}.aliyuncs.com"),
                    region,
                    false,
                )
            }
            Self::Minio => {
                let endpoint = required_endpoint(fields)?;
                (endpoint, S3_DEFAULT_REGION.to_owned(), true)
            }
            Self::Generic => {
                let endpoint = required_endpoint(fields)?;
                let region = required(S3Field::Region, fields.region.as_deref(), is_label)?;
                (endpoint, region, fields.is_path_style)
            }
        };
        Ok(S3Address {
            provider: self,
            endpoint,
            bucket,
            region,
            is_path_style,
            unknown_fields: UnknownFields::default(),
        })
    }
}

/// The facts of a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct S3ProviderFacts {
    /// The key `config.json` and the command line name the provider by.
    pub key: &'static str,
    /// The provider's name.
    pub name: &'static str,
    /// The first word of a storage's default name, `<short name>-<bucket>`.
    pub short_name: &'static str,
    /// The fields the provider takes besides its key, in the window's order.
    pub fields: &'static [S3Field],
    /// The name of the key's id in the provider's console.
    pub key_id_label: &'static str,
    /// The name of the key's secret in the provider's console.
    pub secret_label: &'static str,
    /// The console page where a key is made, for a provider that has one.
    pub console: Option<&'static str>,
}

/// A field of an S3 storage besides its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum S3Field {
    /// The account id of R2.
    Account,
    /// The region.
    Region,
    /// The endpoint of MinIO or of another service.
    Endpoint,
    /// The bucket.
    Bucket,
}

impl S3Field {
    /// Returns the field's flag name, as `bucket`.
    pub fn flag(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Region => "region",
            Self::Endpoint => "endpoint",
            Self::Bucket => "bucket",
        }
    }
}

/// The fields a person gave for an S3 storage, unchecked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct S3Fields {
    /// The account id of R2.
    pub account: Option<String>,
    /// The region.
    pub region: Option<String>,
    /// The endpoint of MinIO or of another service.
    pub endpoint: Option<String>,
    /// The bucket.
    pub bucket: Option<String>,
    /// Whether a generic service's bucket is addressed as
    /// `<endpoint>/<bucket>`.
    pub is_path_style: bool,
}

/// Returns a field's value when it is given and of the right shape.
fn required(
    field: S3Field,
    value: Option<&str>,
    is_valid: fn(&str) -> bool,
) -> Result<String, Refusal> {
    let value = value
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Refusal::storage_field_missing(field.flag()))?;
    if is_valid(value) {
        Ok(value.to_owned())
    } else {
        Err(Refusal::storage_field_invalid(field.flag()))
    }
}

/// Returns the endpoint field, normalized.
fn required_endpoint(fields: &S3Fields) -> Result<String, Refusal> {
    let flag = S3Field::Endpoint.flag();
    let text = fields
        .endpoint
        .as_deref()
        .filter(|text| !text.is_empty())
        .ok_or_else(|| Refusal::storage_field_missing(flag))?;
    normalize_endpoint(text).ok_or_else(|| Refusal::storage_field_invalid(flag))
}

/// Returns whether the text is a region or an account id: lowercase
/// letters, digits and hyphens, at most 64.
fn is_label(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Returns whether the text is a bucket name S3 takes: 3 to 63 lowercase
/// letters, digits, dots and hyphens, starting and ending with a letter or
/// a digit.
fn is_bucket_name(text: &str) -> bool {
    let is_edge =
        |byte: Option<u8>| byte.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    (3..=63).contains(&text.len())
        && is_edge(text.bytes().next())
        && is_edge(text.bytes().last())
        && text.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' || byte == b'-'
        })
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
    use super::*;

    #[test]
    fn a_bucket_address_is_by_path_or_by_virtual_host() {
        let mut address = S3Address {
            provider: S3Provider::Oss,
            endpoint: "https://s3.oss-cn-hangzhou.aliyuncs.com".to_owned(),
            bucket: "gluono".to_owned(),
            region: "cn-hangzhou".to_owned(),
            is_path_style: false,
            unknown_fields: UnknownFields::default(),
        };
        assert_eq!(
            bucket_address(&address),
            "https://gluono.s3.oss-cn-hangzhou.aliyuncs.com"
        );
        address.is_path_style = true;
        address.endpoint = "http://nas.local:9000".to_owned();
        assert_eq!(bucket_address(&address), "http://nas.local:9000/gluono");
    }
    use crate::errors::RefusalCode;

    fn fields(account: Option<&str>, region: Option<&str>, endpoint: Option<&str>) -> S3Fields {
        S3Fields {
            account: account.map(str::to_owned),
            region: region.map(str::to_owned),
            endpoint: endpoint.map(str::to_owned),
            bucket: Some("gluono-main".to_owned()),
            is_path_style: false,
        }
    }

    fn composed(provider: S3Provider, fields: &S3Fields) -> (String, String, bool) {
        let address = provider.address(fields).unwrap();
        assert_eq!(address.provider, provider);
        assert_eq!(address.bucket, "gluono-main");
        (address.endpoint, address.region, address.is_path_style)
    }

    #[test]
    fn each_provider_composes_its_endpoint() {
        let account = "4f2a9c1e0b7d4e3f8a6b5c4d3e2f1a0b";
        let cases = [
            (
                S3Provider::R2,
                fields(Some(account), None, None),
                (
                    format!("https://{account}.r2.cloudflarestorage.com"),
                    "auto",
                    true,
                ),
            ),
            (
                S3Provider::Aws,
                fields(None, Some("eu-west-1"), None),
                (
                    "https://s3.eu-west-1.amazonaws.com".to_owned(),
                    "eu-west-1",
                    false,
                ),
            ),
            (
                S3Provider::B2,
                fields(None, Some("us-west-004"), None),
                (
                    "https://s3.us-west-004.backblazeb2.com".to_owned(),
                    "us-west-004",
                    true,
                ),
            ),
            (
                S3Provider::Cos,
                fields(None, Some("ap-shanghai"), None),
                (
                    "https://cos.ap-shanghai.myqcloud.com".to_owned(),
                    "ap-shanghai",
                    false,
                ),
            ),
            (
                S3Provider::Oss,
                fields(None, Some("cn-hangzhou"), None),
                (
                    "https://s3.oss-cn-hangzhou.aliyuncs.com".to_owned(),
                    "cn-hangzhou",
                    false,
                ),
            ),
            (
                S3Provider::Oss,
                fields(None, Some("oss-cn-hangzhou"), None),
                (
                    "https://s3.oss-cn-hangzhou.aliyuncs.com".to_owned(),
                    "cn-hangzhou",
                    false,
                ),
            ),
            (
                S3Provider::Minio,
                fields(None, None, Some("http://nas.local:9000/")),
                ("http://nas.local:9000".to_owned(), "us-east-1", true),
            ),
            (
                S3Provider::Generic,
                fields(None, Some("auto"), Some("https://s3.example.com")),
                ("https://s3.example.com".to_owned(), "auto", false),
            ),
        ];
        for (provider, fields, (endpoint, region, is_path_style)) in cases {
            assert_eq!(
                composed(provider, &fields),
                (endpoint, region.to_owned(), is_path_style),
                "{provider:?}"
            );
        }
    }

    #[test]
    fn a_generic_service_takes_path_style() {
        let mut given = fields(None, Some("us-east-1"), Some("https://s3.example.com"));
        given.is_path_style = true;
        assert!(composed(S3Provider::Generic, &given).2);
        let refusal = S3Provider::Aws
            .address(&S3Fields {
                is_path_style: true,
                ..fields(None, Some("us-east-1"), None)
            })
            .unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::StorageFieldInvalid);
    }

    #[test]
    fn a_missing_field_is_named() {
        let refusal = S3Provider::R2
            .address(&fields(None, None, None))
            .unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::StorageFieldMissing);
        assert_eq!(refusal.parameters(), &[("field", "account".to_owned())]);
        let refusal = S3Provider::Aws
            .address(&S3Fields {
                bucket: None,
                ..fields(None, Some("us-east-1"), None)
            })
            .unwrap_err();
        assert_eq!(refusal.parameters(), &[("field", "bucket".to_owned())]);
    }

    #[test]
    fn a_field_of_the_wrong_shape_or_provider_is_named() {
        let cases = [
            (
                S3Provider::Aws,
                fields(None, Some("EU West"), None),
                "region",
            ),
            (
                S3Provider::Aws,
                fields(Some("abc"), Some("us-east-1"), None),
                "account",
            ),
            (
                S3Provider::Minio,
                fields(None, None, Some("nas.local:9000")),
                "endpoint",
            ),
            (
                S3Provider::Minio,
                fields(None, None, Some("ftp://nas.local")),
                "endpoint",
            ),
            (
                S3Provider::Minio,
                fields(None, None, Some("http://nas.local/x")),
                "endpoint",
            ),
            (
                S3Provider::Minio,
                fields(None, None, Some("http://u:p@nas.local")),
                "endpoint",
            ),
            (
                S3Provider::Minio,
                fields(None, Some("auto"), Some("http://nas.local")),
                "region",
            ),
        ];
        for (provider, fields, field) in cases {
            let refusal = provider.address(&fields).unwrap_err();
            assert_eq!(refusal.code(), RefusalCode::StorageFieldInvalid, "{field}");
            assert_eq!(refusal.parameters(), &[("field", field.to_owned())]);
        }
    }

    #[test]
    fn a_bucket_name_follows_the_s3_rules() {
        for name in ["abc", "gluono-main", "name-1250000000", "a.b.c"] {
            assert!(is_bucket_name(name), "{name}");
        }
        for name in ["ab", "Gluono", "-abc", "abc-", "a_b", &"a".repeat(64)] {
            assert!(!is_bucket_name(name), "{name}");
        }
    }

    #[test]
    fn every_key_finds_its_provider() {
        for provider in S3Provider::ALL {
            assert_eq!(S3Provider::from_key(provider.facts().key), Some(provider));
            let json = serde_json::to_string(&provider).unwrap();
            assert_eq!(json, format!("\"{}\"", provider.facts().key));
        }
        assert_eq!(S3Provider::from_key("gcs"), None);
    }
}
