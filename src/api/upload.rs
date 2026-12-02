//! X's chunked media upload request shapes, the state machine that runs them
//! over a transport, and the profile image calls that consume a media id.
//!
//! The request builders are pure (`media/upload.json` on X's dedicated upload
//! per chunk, FINALIZE and a STATUS poll, then `account/update_profile_image`
//! or `account/update_profile_banner` with the resulting media id). [`run_upload`]
//! walks them in order over a [`MediaTransport`], so the real client and the
//! tests' mock run the same sequence.

/// The chunked upload endpoint.
///
/// x-web uploads media to its own host, `https://upload.x.com/i/media/upload.json`
/// (the x-web bundle's `St()` table, verified 1 Dec 2026: posting to
/// `x.com/i/api/1.1/media/upload.json` is answered by the WAF with an empty
/// 404, while the upload host accepts the same INIT/APPEND/FINALIZE forms
/// over the session cookies).
pub const MEDIA_UPLOAD_URL: &str = "https://upload.x.com/i/media/upload.json";

/// The legacy API path x-web signs for the JSON metadata write.
pub(crate) const MEDIA_METADATA_PATH: &str = "/1.1/media/metadata/create.json";
/// The signed-in web API route, not the chunked upload host.
pub(crate) const MEDIA_METADATA_URL: &str = "https://x.com/i/api/1.1/media/metadata/create.json";

/// An uploaded attachment and the draft's optional description for it.
#[derive(Clone)]
pub(crate) struct PostMedia {
    /// X's uploaded media id, kept as a string to preserve large ids.
    pub(crate) id: String,
    /// The saved description (photos only).
    pub(crate) alt_text: Option<String>,
}

/// The metadata x-web sends for one image before creating the post.
pub(crate) fn photo_metadata_body(id: &str, description: &str) -> serde_json::Value {
    serde_json::json!({"media_id": id, "alt_text": {"text": description}})
}
/// The avatar write that consumes an uploaded image.
pub const UPDATE_PROFILE_IMAGE_URL: &str =
    "https://x.com/i/api/1.1/account/update_profile_image.json";
/// The banner write that consumes an uploaded image.
pub const UPDATE_PROFILE_BANNER_URL: &str =
    "https://x.com/i/api/1.1/account/update_profile_banner.json";
/// The banner removal, which takes no media.
pub const REMOVE_PROFILE_BANNER_URL: &str =
    "https://x.com/i/api/1.1/account/remove_profile_banner.json";

/// x-web's APPEND chunk size (5 MiB). An image fits in one chunk; a video is
/// split on these boundaries.
pub const MEDIA_CHUNK: usize = 5 * 1024 * 1024;

/// The media category x-web gives a profile image upload.
pub const PROFILE_IMAGE_CATEGORY: &str = "tweet_image";
/// The media category a post's photo rides (same value as a profile picture).
pub const TWEET_IMAGE_CATEGORY: &str = "tweet_image";
/// The media category a post's video rides; X processes it asynchronously.
pub const TWEET_VIDEO_CATEGORY: &str = "tweet_video";
/// The media category an animated GIF rides.
pub const TWEET_GIF_CATEGORY: &str = "tweet_gif";

/// One APPEND segment: the chunk's index and its byte range in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaChunk {
    /// The segment index the APPEND names.
    pub index: u32,
    /// The chunk's first byte.
    pub start: usize,
    /// One past the chunk's last byte.
    pub end: usize,
}

/// The four requests of one chunked image upload: INIT, one APPEND per chunk,
/// FINALIZE and the STATUS poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageUploadPlan {
    /// The INIT form.
    pub init: Vec<(&'static str, String)>,
    /// The APPEND requests, in order.
    pub appends: Vec<MediaChunk>,
    /// The FINALIZE form.
    pub finalize: Vec<(&'static str, String)>,
    /// The STATUS form x-web polls after FINALIZE.
    pub status: Vec<(&'static str, String)>,
}

/// The media type the sheet's JPEG re-encode declares.
pub const PROFILE_IMAGE_MEDIA_TYPE: &str = "image/jpeg";

/// The requests one image upload makes, in order, once INIT has answered its
/// media id: INIT, one APPEND per chunk, FINALIZE, the STATUS poll and the
/// avatar/banner write that publishes the processed media.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadSequence {
    /// The opening INIT form (no media id yet).
    pub init: Vec<(&'static str, String)>,
    /// One APPEND form per chunk, each naming the media id.
    pub appends: Vec<Vec<(&'static str, String)>>,
    /// The closing FINALIZE form.
    pub finalize: Vec<(&'static str, String)>,
    /// The STATUS form x-web polls while the picture is processed.
    pub status: Vec<(&'static str, String)>,
    /// The avatar or banner write, with the switches the user card needs.
    pub publish: Vec<(&'static str, String)>,
}

/// The full request sequence for a plan and the media id INIT answered.
pub fn sequence_for(plan: &ImageUploadPlan, media_id: &str, banner: bool) -> UploadSequence {
    UploadSequence {
        init: plan.init.clone(),
        appends: plan
            .appends
            .iter()
            .map(|chunk| append_form(media_id, chunk.index))
            .collect(),
        finalize: finalize_form(media_id),
        status: status_form(media_id),
        publish: if banner {
            update_profile_banner_form(media_id)
        } else {
            update_profile_image_form(media_id)
        },
    }
}

/// The INIT form for a file of `total_bytes`.
pub fn init_form(total_bytes: usize, media_type: &str) -> Vec<(&'static str, String)> {
    init_form_for(total_bytes, media_type, PROFILE_IMAGE_CATEGORY)
}

/// The INIT form with an explicit media category (`tweet_image`,
/// `tweet_video` or `tweet_gif`), which is where a post's media differ from
/// a profile picture.
pub fn init_form_for(
    total_bytes: usize,
    media_type: &str,
    category: &'static str,
) -> Vec<(&'static str, String)> {
    vec![
        ("command", String::from("INIT")),
        ("total_bytes", total_bytes.to_string()),
        ("media_type", media_type.to_owned()),
        ("media_category", String::from(category)),
    ]
}

/// The APPEND form for one chunk; the chunk itself rides the request body.
pub fn append_form(media_id: &str, segment_index: u32) -> Vec<(&'static str, String)> {
    vec![
        ("command", String::from("APPEND")),
        ("media_id", media_id.to_owned()),
        ("segment_index", segment_index.to_string()),
    ]
}

/// The FINALIZE form once every chunk is uploaded.
pub fn finalize_form(media_id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("command", String::from("FINALIZE")),
        ("media_id", media_id.to_owned()),
    ]
}

/// The STATUS form x-web polls until an upload is processed.
pub fn status_form(media_id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("command", String::from("STATUS")),
        ("media_id", media_id.to_owned()),
    ]
}

/// Splits `total_bytes` into x-web's APPEND chunks.
///
/// An empty file still needs one (empty) segment, the way the web client
/// always sends at least one APPEND.
pub fn chunk_ranges(total_bytes: usize, chunk: usize) -> Vec<MediaChunk> {
    let chunk = chunk.max(1);
    if total_bytes == 0 {
        return vec![MediaChunk {
            index: 0,
            start: 0,
            end: 0,
        }];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while start < total_bytes {
        let end = (start + chunk).min(total_bytes);
        chunks.push(MediaChunk { index, start, end });
        start = end;
        index = index.saturating_add(1);
    }
    chunks
}

/// The whole image upload plan for a file of `total_bytes`.
pub fn plan_image_upload(total_bytes: usize, media_type: &str) -> ImageUploadPlan {
    plan_upload(total_bytes, media_type, PROFILE_IMAGE_CATEGORY)
}

/// The whole upload plan for a post's media: the same INIT/APPEND/FINALIZE/
/// STATUS shape, with the post's category.
pub fn plan_upload(
    total_bytes: usize,
    media_type: &str,
    category: &'static str,
) -> ImageUploadPlan {
    ImageUploadPlan {
        init: init_form_for(total_bytes, media_type, category),
        appends: chunk_ranges(total_bytes, MEDIA_CHUNK),
        finalize: finalize_form(""),
        status: status_form(""),
    }
}

/// The banner removal form: the switches and `return_user`, with no media.
pub fn remove_profile_banner_form() -> Vec<(&'static str, String)> {
    let mut form: Vec<(&'static str, String)> = super::PROFILE_FORM_SWITCHES
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    form.push(("return_user", String::from("true")));
    form
}

/// The avatar write: the profile switches, the uploaded media id and the user
/// card in the answer.
pub fn update_profile_image_form(media_id: &str) -> Vec<(&'static str, String)> {
    image_form(media_id)
}

/// The banner write, shaped like the avatar's.
pub fn update_profile_banner_form(media_id: &str) -> Vec<(&'static str, String)> {
    image_form(media_id)
}

/// The shared image form: the user-card switches every profile write carries,
/// `return_user`, and the uploaded `media_id`.
fn image_form(media_id: &str) -> Vec<(&'static str, String)> {
    let mut form: Vec<(&'static str, String)> = super::PROFILE_FORM_SWITCHES
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    form.push(("return_user", String::from("true")));
    form.push(("media_id", media_id.to_owned()));
    form
}

/// What a STATUS poll (or FINALIZE) says about the uploaded media.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaStatus {
    /// X finished processing the picture; its media id may be published.
    Succeeded,
    /// X is still processing; poll again after the pause.
    Pending { after_secs: u64 },
    /// X could not process the picture; the message is its own.
    Failed(String),
}

/// One request of an upload, as the transport receives it.
#[derive(Debug)]
pub enum UploadCall<'a> {
    /// INIT: the opening form.
    Init(&'a [(&'static str, String)]),
    /// APPEND: the form and the chunk's bytes.
    Append {
        /// The APPEND form naming the media id and segment.
        form: &'a [(&'static str, String)],
        /// The chunk itself.
        bytes: &'a [u8],
    },
    /// FINALIZE: the closing form.
    Finalize(&'a [(&'static str, String)]),
    /// STATUS: the poll form.
    Status(&'a [(&'static str, String)]),
}

impl UploadCall<'_> {
    /// The call's name, for logs and test diagnostics.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Init(_) => "INIT",
            Self::Append { .. } => "APPEND",
            Self::Finalize(_) => "FINALIZE",
            Self::Status(_) => "STATUS",
        }
    }
}

/// The transport an upload runs over: the real client's multipart POST, or a
/// test's recorded mock.
pub trait MediaTransport {
    /// Sends one call and returns X's JSON answer.
    fn send(&mut self, call: UploadCall<'_>) -> anyhow::Result<serde_json::Value>;
}

/// The most STATUS polls one upload makes before giving up.
pub const MAX_STATUS_POLLS: usize = 20;

/// One upload's media id and the state FINALIZE left it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadProgress {
    /// The media id INIT assigned.
    pub media_id: String,
    /// Whether X is still processing the picture.
    pub status: MediaStatus,
}

/// Runs the request half of an upload: INIT, one APPEND per chunk, FINALIZE.
///
/// The caller then polls [`poll_upload`] until the media is processed and
/// publishes it; keeping the poll out of here lets the caller wait on its own
/// executor instead of parking a thread.
pub fn start_upload(
    transport: &mut impl MediaTransport,
    plan: &ImageUploadPlan,
    bytes: &[u8],
) -> anyhow::Result<UploadProgress> {
    let init = transport.send(UploadCall::Init(&plan.init))?;
    let media_id =
        media_id_of(&init).ok_or_else(|| anyhow::anyhow!("media INIT answered no media id"))?;
    for chunk in &plan.appends {
        let form = append_form(&media_id, chunk.index);
        let end = chunk.end.min(bytes.len());
        let start = chunk.start.min(end);
        transport.send(UploadCall::Append {
            form: &form,
            bytes: &bytes[start..end],
        })?;
    }
    let finalize = finalize_form(&media_id);
    let answer = transport.send(UploadCall::Finalize(&finalize))?;
    Ok(UploadProgress {
        media_id,
        status: media_status(&answer),
    })
}

/// Asks X for the processing state of one uploaded media id.
pub fn poll_upload(
    transport: &mut impl MediaTransport,
    media_id: &str,
) -> anyhow::Result<MediaStatus> {
    let form = status_form(media_id);
    let answer = transport.send(UploadCall::Status(&form))?;
    Ok(media_status(&answer))
}

/// Runs a whole upload synchronously: start, then STATUS polls until X says
/// the picture is processed. Returns the media id.
///
/// `pause` is called with the seconds X asked to wait before each poll; the
/// live client polls through its executor instead ([`start_upload`] and
/// [`poll_upload`]), and this composite serves tests and simple callers.
pub fn run_upload(
    transport: &mut impl MediaTransport,
    plan: &ImageUploadPlan,
    bytes: &[u8],
    pause: &mut dyn FnMut(u64),
) -> anyhow::Result<String> {
    let UploadProgress {
        media_id,
        mut status,
    } = start_upload(transport, plan, bytes)?;
    let mut polls = 0;
    while let MediaStatus::Pending { after_secs } = status {
        if polls >= MAX_STATUS_POLLS {
            anyhow::bail!("media {media_id} was still processing after {MAX_STATUS_POLLS} polls");
        }
        pause(after_secs);
        status = poll_upload(transport, &media_id)?;
        polls = polls.saturating_add(1);
    }
    match status {
        MediaStatus::Failed(message) => anyhow::bail!("media {media_id} failed: {message}"),
        MediaStatus::Succeeded | MediaStatus::Pending { .. } => Ok(media_id),
    }
}

/// The media id an INIT (or FINALIZE) answer carries, as a string.
pub fn media_id_of(answer: &serde_json::Value) -> Option<String> {
    if let Some(text) = answer
        .get("media_id_string")
        .and_then(|value| value.as_str())
    {
        return Some(text.to_owned());
    }
    let id = answer.get("media_id")?;
    if let Some(text) = id.as_str() {
        return Some(text.to_owned());
    }
    id.as_u64().map(|number| number.to_string())
}

/// What an answer's `processing_info` says, defaulting to success when the
/// picture needed no asynchronous processing (images usually do not).
pub fn media_status(answer: &serde_json::Value) -> MediaStatus {
    let Some(info) = answer.get("processing_info") else {
        return MediaStatus::Succeeded;
    };
    let state = info
        .get("state")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    match state {
        "failed" => {
            let message = info
                .get("error")
                .and_then(|error| {
                    error
                        .get("message")
                        .and_then(|value| value.as_str())
                        .or_else(|| error.get("name").and_then(|value| value.as_str()))
                })
                .unwrap_or("X could not process the picture");
            MediaStatus::Failed(message.to_owned())
        }
        "pending" | "in_progress" | "registered" => MediaStatus::Pending {
            after_secs: info
                .get("check_after_secs")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1),
        },
        _ => MediaStatus::Succeeded,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MEDIA_CHUNK, MEDIA_UPLOAD_URL, PROFILE_IMAGE_CATEGORY, append_form, chunk_ranges,
        finalize_form, init_form, plan_image_upload, status_form, update_profile_banner_form,
        update_profile_image_form,
    };

    #[test]
    fn photo_metadata_is_json_with_one_string_media_id_and_nested_alt_text() {
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/photo_metadata.json")).unwrap();
        assert_eq!(
            super::photo_metadata_body("1888888888888888888", "Orange clouds\nabove a lake."),
            expected
        );
        assert_eq!(
            super::MEDIA_METADATA_URL.strip_prefix("https://x.com/i/api"),
            Some(super::MEDIA_METADATA_PATH)
        );
    }

    #[test]
    fn the_upload_posts_to_x_webs_dedicated_upload_host() {
        // The x.com/i/api route answers the same form with an empty WAF
        // 404; the upload host is what x-web's own bundle posts to.
        assert_eq!(MEDIA_UPLOAD_URL, "https://upload.x.com/i/media/upload.json");
    }

    fn field<'a>(form: &'a [(&'static str, String)], name: &str) -> Option<&'a str> {
        form.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn an_image_upload_opens_with_init() {
        let init = init_form(48_213, "image/jpeg");
        assert_eq!(field(&init, "command"), Some("INIT"));
        assert_eq!(field(&init, "total_bytes"), Some("48213"));
        assert_eq!(field(&init, "media_type"), Some("image/jpeg"));
        assert_eq!(field(&init, "media_category"), Some(PROFILE_IMAGE_CATEGORY));
    }

    #[test]
    fn append_and_finalize_name_the_media_and_segment() {
        let append = append_form("1234", 2);
        assert_eq!(field(&append, "command"), Some("APPEND"));
        assert_eq!(field(&append, "media_id"), Some("1234"));
        assert_eq!(field(&append, "segment_index"), Some("2"));
        let finalize = finalize_form("1234");
        assert_eq!(field(&finalize, "command"), Some("FINALIZE"));
        assert_eq!(field(&finalize, "media_id"), Some("1234"));
        let status = status_form("1234");
        assert_eq!(field(&status, "command"), Some("STATUS"));
    }

    #[test]
    fn chunks_cover_the_file_in_five_mib_segments() {
        let one = chunk_ranges(48_213, MEDIA_CHUNK);
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].index, one[0].start, one[0].end), (0, 0, 48_213));

        let two = chunk_ranges(MEDIA_CHUNK + 100, MEDIA_CHUNK);
        assert_eq!(two.len(), 2);
        assert_eq!(
            (two[0].index, two[0].start, two[0].end),
            (0, 0, MEDIA_CHUNK)
        );
        assert_eq!(
            (two[1].index, two[1].start, two[1].end),
            (1, MEDIA_CHUNK, MEDIA_CHUNK + 100)
        );

        // An empty file still sends one segment, as the web client does.
        let empty = chunk_ranges(0, MEDIA_CHUNK);
        assert_eq!(empty.len(), 1);
        assert_eq!((empty[0].start, empty[0].end), (0, 0));
    }

    #[test]
    fn a_plan_pairs_init_with_the_chunks_and_finalize() {
        let plan = plan_image_upload(100, "image/png");
        assert_eq!(field(&plan.init, "command"), Some("INIT"));
        assert_eq!(plan.appends.len(), 1);
        assert_eq!(plan.appends[0].end, 100);
        assert_eq!(field(&plan.finalize, "command"), Some("FINALIZE"));
        assert_eq!(field(&plan.status, "command"), Some("STATUS"));
    }

    #[test]
    fn the_banner_removal_form_carries_only_the_switches() {
        let form = super::remove_profile_banner_form();
        assert_eq!(field(&form, "return_user"), Some("true"));
        assert_eq!(field(&form, "media_id"), None);
        assert!(form.iter().any(|(key, _)| *key == "include_blocking"));
    }

    #[test]
    fn the_avatar_and_banner_forms_carry_the_media_id_and_switches() {
        for form in [
            update_profile_image_form("99"),
            update_profile_banner_form("99"),
        ] {
            assert_eq!(field(&form, "media_id"), Some("99"));
            assert_eq!(field(&form, "return_user"), Some("true"));
            assert_eq!(field(&form, "include_blocking"), Some("1"));
            assert_eq!(field(&form, "skip_status"), Some("1"));
        }
    }
}

#[cfg(test)]
mod upload_tests {
    use std::collections::VecDeque;

    use serde_json::{Value, json};

    use super::{MAX_STATUS_POLLS, MediaTransport, UploadCall, plan_image_upload, run_upload};

    /// A transport that records each call, replays canned answers and can fail
    /// on one chosen call.
    #[derive(Default)]
    struct MockUpload {
        calls: Vec<String>,
        forms: Vec<Vec<(String, String)>>,
        chunks: Vec<Vec<u8>>,
        answers: VecDeque<Value>,
        fail_at: Option<usize>,
    }

    impl MockUpload {
        fn answering(answers: &[Value]) -> Self {
            Self {
                answers: answers.iter().cloned().collect(),
                ..Self::default()
            }
        }

        fn failing_at(index: usize) -> Self {
            Self {
                fail_at: Some(index),
                ..Self::default()
            }
        }

        fn field(&self, call: usize, name: &str) -> Option<&str> {
            self.forms
                .get(call)?
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        }
    }

    impl MediaTransport for MockUpload {
        fn send(&mut self, call: UploadCall<'_>) -> anyhow::Result<Value> {
            self.calls.push(call.name().to_owned());
            let form = match &call {
                UploadCall::Init(form) | UploadCall::Finalize(form) | UploadCall::Status(form) => {
                    (*form).to_vec()
                }
                UploadCall::Append { form, bytes } => {
                    self.chunks.push(bytes.to_vec());
                    (*form).to_vec()
                }
            };
            self.forms.push(
                form.into_iter()
                    .map(|(key, value)| (key.to_owned(), value))
                    .collect(),
            );
            if self.fail_at == Some(self.calls.len()) {
                anyhow::bail!("mock transport refused call {}", self.calls.len());
            }
            Ok(self
                .answers
                .pop_front()
                .unwrap_or_else(|| json!({"media_id_string": "42"})))
        }
    }

    fn pause_log() -> (std::rc::Rc<std::cell::RefCell<Vec<u64>>>, impl FnMut(u64)) {
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = std::rc::Rc::clone(&log);
        (log, move |secs| sink.borrow_mut().push(secs))
    }

    #[test]
    fn an_upload_runs_init_append_finalize_and_returns_the_media_id() {
        let plan = plan_image_upload(5, "image/jpeg");
        let mut mock = MockUpload::answering(&[json!({"media_id_string": "7001"})]);
        let (pauses, mut pause) = pause_log();
        let id = run_upload(&mut mock, &plan, b"hello", &mut pause).expect("upload");
        assert_eq!(id, "7001");
        assert_eq!(mock.calls, ["INIT", "APPEND", "FINALIZE"]);
        assert_eq!(mock.field(1, "command"), Some("APPEND"));
        assert_eq!(mock.field(1, "media_id"), Some("7001"));
        assert_eq!(mock.field(1, "segment_index"), Some("0"));
        assert_eq!(mock.chunks, [b"hello".to_vec()]);
        assert!(
            pauses.borrow().is_empty(),
            "no poll without a pending state"
        );
    }

    #[test]
    fn a_pending_finalize_polls_status_until_it_succeeds() {
        let plan = plan_image_upload(5, "image/jpeg");
        let mut mock = MockUpload::answering(&[
            json!({"media_id_string": "9"}),
            // APPEND's answer is ignored; FINALIZE then says still processing.
            json!({"media_id_string": "9"}),
            json!({"media_id_string": "9", "processing_info": {"state": "pending", "check_after_secs": 3}}),
            json!({"media_id_string": "9", "processing_info": {"state": "succeeded"}}),
        ]);
        let (pauses, mut pause) = pause_log();
        let id = run_upload(&mut mock, &plan, b"hello", &mut pause).expect("upload");
        assert_eq!(id, "9");
        assert_eq!(mock.calls, ["INIT", "APPEND", "FINALIZE", "STATUS"]);
        assert_eq!(pauses.borrow().as_slice(), [3]);
        assert_eq!(mock.field(3, "command"), Some("STATUS"));
    }

    #[test]
    fn a_failed_processing_state_stops_the_upload_with_xs_message() {
        let plan = plan_image_upload(5, "image/jpeg");
        let mut mock = MockUpload::answering(&[
            json!({"media_id_string": "9"}),
            json!({"media_id_string": "9"}),
            json!({"media_id_string": "9", "processing_info": {"state": "failed", "error": {"name": "InvalidMedia", "message": "Unsupported image"}}}),
        ]);
        let (_, mut pause) = pause_log();
        let error = run_upload(&mut mock, &plan, b"hello", &mut pause).expect_err("fails");
        let text = error.to_string();
        assert!(text.contains("Unsupported image"), "{text}");
        assert_eq!(mock.calls, ["INIT", "APPEND", "FINALIZE"]);
    }

    #[test]
    fn init_without_a_media_id_sends_nothing_more() {
        let plan = plan_image_upload(5, "image/jpeg");
        let mut mock = MockUpload::answering(&[json!({"error": "no media"})]);
        let (_, mut pause) = pause_log();
        let error = run_upload(&mut mock, &plan, b"hello", &mut pause).expect_err("fails");
        assert!(error.to_string().contains("no media id"), "{error}");
        assert_eq!(mock.calls, ["INIT"]);
    }

    #[test]
    fn a_refused_append_does_not_finalize() {
        let plan = plan_image_upload(5, "image/jpeg");
        let mut mock = MockUpload::answering(&[json!({"media_id_string": "9"})]);
        mock.fail_at = Some(2);
        let (_, mut pause) = pause_log();
        assert!(run_upload(&mut mock, &plan, b"hello", &mut pause).is_err());
        assert_eq!(mock.calls, ["INIT", "APPEND"]);
    }

    #[test]
    fn a_numeric_media_id_still_names_the_appends() {
        let plan = plan_image_upload(5, "image/jpeg");
        let mut mock = MockUpload::answering(&[json!({"media_id": 12345})]);
        let (_, mut pause) = pause_log();
        let id = run_upload(&mut mock, &plan, b"hello", &mut pause).expect("upload");
        assert_eq!(id, "12345");
        assert_eq!(mock.field(1, "media_id"), Some("12345"));
    }

    #[test]
    fn every_chunk_rides_its_own_append_with_its_bytes() {
        let mut plan = plan_image_upload(6, "image/jpeg");
        plan.appends = super::chunk_ranges(6, 4);
        let mut mock = MockUpload::answering(&[json!({"media_id_string": "9"})]);
        let (_, mut pause) = pause_log();
        run_upload(&mut mock, &plan, b"abcdef", &mut pause).expect("upload");
        assert_eq!(mock.calls, ["INIT", "APPEND", "APPEND", "FINALIZE"]);
        assert_eq!(mock.chunks, [b"abcd".to_vec(), b"ef".to_vec()]);
        assert_eq!(mock.field(1, "segment_index"), Some("0"));
        assert_eq!(mock.field(2, "segment_index"), Some("1"));
    }

    #[test]
    fn a_picture_that_never_finishes_processing_gives_up() {
        let plan = plan_image_upload(5, "image/jpeg");
        let pending = json!({"media_id_string": "9", "processing_info": {"state": "pending"}});
        let mut answers = vec![
            json!({"media_id_string": "9"}),
            json!({"media_id_string": "9"}),
            pending.clone(),
        ];
        answers.extend(std::iter::repeat_n(pending, MAX_STATUS_POLLS));
        let mut mock = MockUpload::answering(&answers);
        let (pauses, mut pause) = pause_log();
        let error = run_upload(&mut mock, &plan, b"hello", &mut pause).expect_err("fails");
        assert!(error.to_string().contains("still processing"), "{error}");
        assert_eq!(pauses.borrow().len(), MAX_STATUS_POLLS);
    }
}
