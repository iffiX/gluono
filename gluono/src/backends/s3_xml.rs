//! The XML answers of S3: a list page, an error, a new multipart upload, a
//! copied part, and the request that completes a multipart upload.

use quick_xml::Reader;
use quick_xml::escape::{escape, unescape};
use quick_xml::events::Event;

use crate::backends::s3_date::parse_iso_date;
use crate::backends::{ListPosition, ObjectInfo, ObjectKey, ObjectListPage};
use crate::errors::StorageRequestError;

/// Returns the page of a `ListObjectsV2` answer. An entry whose key Gluono
/// cannot address is left out.
///
/// # Errors
///
/// Returns [`StorageRequestError::AnswerInvalid`] when the answer is no XML,
/// an entry lacks its size or date, or a truncated list has no next token.
pub fn parse_list_page(xml: &str) -> Result<ObjectListPage, StorageRequestError> {
    let mut objects = Vec::new();
    let mut is_truncated = false;
    let mut next_token = None;
    let mut entry = ListEntry::default();
    for (path, text) in flatten(xml)? {
        match path.as_str() {
            "ListBucketResult/IsTruncated" => is_truncated = text == "true",
            "ListBucketResult/NextContinuationToken" => next_token = Some(text),
            "ListBucketResult/Contents/Key" => entry.key = Some(text),
            "ListBucketResult/Contents/Size" => entry.size = Some(text),
            "ListBucketResult/Contents/LastModified" => entry.last_modified = Some(text),
            "ListBucketResult/Contents" => {
                if let Some(object) = std::mem::take(&mut entry).into_info()? {
                    objects.push(object);
                }
            }
            _ => {}
        }
    }
    let next = match (is_truncated, next_token) {
        (false, _) => None,
        (true, Some(token)) if !token.is_empty() => Some(ListPosition::new(token)),
        (true, _) => return Err(StorageRequestError::AnswerInvalid),
    };
    Ok(ObjectListPage { objects, next })
}

/// Returns the code and the message of an `<Error>` answer, or `None` when
/// the text is no such answer.
pub fn parse_error(xml: &str) -> Option<(String, String)> {
    let mut code = None;
    let mut message = String::new();
    for (path, text) in flatten(xml).ok()? {
        match path.as_str() {
            "Error/Code" => code = Some(text),
            "Error/Message" => message = text,
            _ => {}
        }
    }
    Some((code?, message))
}

/// Returns the upload id of a `CreateMultipartUpload` answer.
///
/// # Errors
///
/// Returns [`StorageRequestError::AnswerInvalid`] when the answer has none.
pub fn parse_upload_id(xml: &str) -> Result<String, StorageRequestError> {
    find(xml, "InitiateMultipartUploadResult/UploadId")
}

/// Returns the ETag of an `UploadPartCopy` answer.
///
/// # Errors
///
/// Returns [`StorageRequestError::AnswerInvalid`] when the answer has none.
pub fn parse_copy_part_etag(xml: &str) -> Result<String, StorageRequestError> {
    find(xml, "CopyPartResult/ETag")
}

/// Returns the body of a `CompleteMultipartUpload` request.
///
/// # Arguments
///
/// * `etags` - Each part's ETag, in part order from part 1.
pub fn complete_upload_body(etags: &[String]) -> String {
    let mut body = String::from("<CompleteMultipartUpload>");
    for (index, etag) in etags.iter().enumerate() {
        body.push_str(&format!(
            "<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>",
            index + 1,
            escape(etag.as_str())
        ));
    }
    body.push_str("</CompleteMultipartUpload>");
    body
}

/// Returns the text of the first element at the path.
fn find(xml: &str, wanted: &str) -> Result<String, StorageRequestError> {
    flatten(xml)?
        .into_iter()
        .find(|(path, text)| path == wanted && !text.is_empty())
        .map(|(_, text)| text)
        .ok_or(StorageRequestError::AnswerInvalid)
}

/// Returns each element of the document in the order it closes, as its
/// path of local names joined by `/` and its text, unescaped.
fn flatten(xml: &str) -> Result<Vec<(String, String)>, StorageRequestError> {
    let mut reader = Reader::from_str(xml);
    let mut path: Vec<String> = Vec::new();
    let mut raw = String::new();
    let mut elements = Vec::new();
    loop {
        match reader
            .read_event()
            .map_err(|_| StorageRequestError::AnswerInvalid)?
        {
            Event::Start(start) => {
                let name = start.local_name().as_ref().to_owned();
                path.push(name);
                raw.clear();
            }
            Event::Empty(start) => {
                let name = start.local_name().as_ref().to_owned();
                path.push(name);
                elements.push((path.join("/"), String::new()));
                path.pop();
            }
            Event::Text(text) => raw.push_str(&text.xml10_content()),
            Event::CData(data) => raw.push_str(&escape(data.into_inner())),
            Event::GeneralRef(reference) => {
                raw.push('&');
                raw.push_str(&reference);
                raw.push(';');
            }
            Event::End(_) => {
                let text = unescape(&raw)
                    .map_err(|_| StorageRequestError::AnswerInvalid)?
                    .into_owned();
                elements.push((path.join("/"), text));
                path.pop();
                raw.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if path.is_empty() && !elements.is_empty() {
        Ok(elements)
    } else {
        Err(StorageRequestError::AnswerInvalid)
    }
}

/// The fields of a list entry, as they are read.
#[derive(Default)]
struct ListEntry {
    key: Option<String>,
    size: Option<String>,
    last_modified: Option<String>,
}

impl ListEntry {
    /// Returns the object, or `None` for a key Gluono cannot address.
    fn into_info(self) -> Result<Option<ObjectInfo>, StorageRequestError> {
        let invalid = StorageRequestError::AnswerInvalid;
        let size = self
            .size
            .and_then(|size| size.parse().ok())
            .ok_or(StorageRequestError::AnswerInvalid)?;
        let stored_at = self
            .last_modified
            .as_deref()
            .and_then(parse_iso_date)
            .ok_or(invalid)?;
        Ok(self
            .key
            .as_deref()
            .and_then(ObjectKey::parse)
            .map(|key| ObjectInfo {
                key,
                size,
                stored_at,
            }))
    }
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
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    // A truncated page MinIO returned to `list-type=2&max-keys=2`, its
    // owner fields cut.
    const TRUNCATED_PAGE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>gluono</Name><Prefix>lab/</Prefix><KeyCount>2</KeyCount><MaxKeys>2</MaxKeys><IsTruncated>true</IsTruncated><Contents><Key>lab/e3/01/ec/01ecf47a</Key><LastModified>2026-12-23T07:45:32.000Z</LastModified><ETag>&#34;8f1d&#34;</ETag><Size>209715200</Size><StorageClass>STANDARD</StorageClass></Contents><Contents><Key>lab/e3/a&amp;b</Key><LastModified>2026-12-23T07:45:33.120Z</LastModified><ETag>&#34;9a0e&#34;</ETag><Size>0</Size><StorageClass>STANDARD</StorageClass></Contents><NextContinuationToken>1Ueu3ZtzQ/H4R+tVgvh1Nw==</NextContinuationToken><EncodingType></EncodingType></ListBucketResult>"#;

    // The last page of the same list.
    const LAST_PAGE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>gluono</Name><Prefix>lab/</Prefix><KeyCount>1</KeyCount><MaxKeys>2</MaxKeys><ContinuationToken>1Ueu3ZtzQ/H4R+tVgvh1Nw==</ContinuationToken><IsTruncated>false</IsTruncated><Contents><Key>lab/e3/85/61/856122c3</Key><LastModified>2026-12-23T07:45:34.000Z</LastModified><ETag>&#34;77ac&#34;</ETag><Size>1048576</Size><StorageClass>STANDARD</StorageClass></Contents></ListBucketResult>"#;

    // A list with no object.
    const EMPTY_PAGE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>gluono</Name><Prefix>none/</Prefix><KeyCount>0</KeyCount><MaxKeys>1000</MaxKeys><IsTruncated>false</IsTruncated></ListBucketResult>"#;

    #[test]
    fn a_truncated_page_has_its_objects_and_the_next_token() {
        let page = parse_list_page(TRUNCATED_PAGE).unwrap();
        assert_eq!(page.objects.len(), 2);
        assert_eq!(page.objects[0].key.as_str(), "lab/e3/01/ec/01ecf47a");
        assert_eq!(page.objects[0].size, 209_715_200);
        assert_eq!(
            page.objects[0].stored_at,
            UNIX_EPOCH + Duration::from_secs(1_798_011_932)
        );
        assert_eq!(page.objects[1].key.as_str(), "lab/e3/a&b");
        assert_eq!(page.objects[1].size, 0);
        assert_eq!(
            page.next,
            Some(ListPosition::new("1Ueu3ZtzQ/H4R+tVgvh1Nw==".to_owned()))
        );
    }

    #[test]
    fn the_last_page_has_no_next_token() {
        let page = parse_list_page(LAST_PAGE).unwrap();
        assert_eq!(page.objects.len(), 1);
        assert_eq!(page.next, None);
        assert_eq!(parse_list_page(EMPTY_PAGE).unwrap().objects, []);
    }

    #[test]
    fn a_truncated_page_without_a_token_is_refused() {
        let xml = TRUNCATED_PAGE.replace(
            "<NextContinuationToken>1Ueu3ZtzQ/H4R+tVgvh1Nw==</NextContinuationToken>",
            "",
        );
        assert!(matches!(
            parse_list_page(&xml),
            Err(StorageRequestError::AnswerInvalid)
        ));
    }

    #[test]
    fn a_key_gluono_cannot_address_is_left_out() {
        let xml = LAST_PAGE.replace("lab/e3/85/61/856122c3", "lab/../escape");
        assert_eq!(parse_list_page(&xml).unwrap().objects, []);
    }

    #[test]
    fn text_that_is_no_list_is_refused() {
        for xml in ["", "not xml", "<ListBucketResult><Contents>", "<a></b>"] {
            assert!(parse_list_page(xml).is_err(), "{xml}");
        }
        let xml = LAST_PAGE.replace("<Size>1048576</Size>", "<Size>big</Size>");
        assert!(parse_list_page(&xml).is_err());
    }

    #[test]
    fn an_error_answer_keeps_its_code() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Error><Code>SignatureDoesNotMatch</Code><Message>The request signature we calculated does not match the signature you provided.</Message><Key>a</Key><RequestId>188</RequestId></Error>"#;
        let (code, message) = parse_error(xml).unwrap();
        assert_eq!(code, "SignatureDoesNotMatch");
        assert!(message.starts_with("The request signature"), "{message}");
        assert_eq!(parse_error("<CopyObjectResult></CopyObjectResult>"), None);
        assert_eq!(parse_error(""), None);
    }

    #[test]
    fn the_multipart_answers_parse() {
        let created = r#"<?xml version="1.0" encoding="UTF-8"?>
<InitiateMultipartUploadResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Bucket>gluono</Bucket><Key>a</Key><UploadId>ZjQ4-OTlh</UploadId></InitiateMultipartUploadResult>"#;
        assert_eq!(parse_upload_id(created).unwrap(), "ZjQ4-OTlh");
        let copied = r#"<CopyPartResult><LastModified>2026-12-23T07:45:32.000Z</LastModified><ETag>&quot;5d41&quot;</ETag></CopyPartResult>"#;
        assert_eq!(parse_copy_part_etag(copied).unwrap(), "\"5d41\"");
        assert!(parse_upload_id("<Other/>").is_err());
    }

    #[test]
    fn the_complete_body_numbers_its_parts_from_one() {
        let body = complete_upload_body(&["\"a1\"".to_owned(), "\"b2\"".to_owned()]);
        assert_eq!(
            body,
            "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>&quot;a1&quot;</ETag></Part><Part><PartNumber>2</PartNumber><ETag>&quot;b2&quot;</ETag></Part></CompleteMultipartUpload>"
        );
    }
}
