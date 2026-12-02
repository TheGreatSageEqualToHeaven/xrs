//! A reader for X's Jetfuel timeline frames.
//!
//! An Explore sports frame does not carry JSON: its cards travel as a binary
//! token stream. A value is a tag byte, then a length byte, then its bytes:
//! `0x00` before a text (a team's abbreviation, a score) and `0x0b` before a
//! URL (a crest). Keys and symbols are the same strings without a tag byte, and
//! a `0x11` token refers back to a string already read. Every other byte is a
//! number or a structural tag.
//!
//! The reader walks that stream in document order: a `game_tile` element is
//! followed by its fields, so a tile reads as `game_status` and its symbol,
//! `position` and the match id, then each team's crest, abbreviation and score.

/// One team row of a sports tile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JetfuelTeam {
    /// The abbreviation X prints ("MAN").
    pub name: String,
    /// The goals, when the frame carries them.
    pub score: Option<i64>,
    /// The crest or flag beside the abbreviation.
    pub logo: Option<String>,
}

/// One game tile of the sports carousel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JetfuelGame {
    /// "Final", "Scheduled", "Today" or a date word.
    pub status: String,
    /// The kick-off time, when the frame carries one.
    pub time: Option<String>,
    /// The in-game clock when a match is live.
    pub clock: Option<String>,
    /// X's match id, the tile's own identity.
    pub id: String,
    /// The team rows, in X's order.
    pub teams: Vec<JetfuelTeam>,
}

/// The tag byte before a text value.
const TAG_TEXT: u8 = 0x00;
/// The tag byte before a URL value.
const TAG_URL: u8 = 0x0b;
/// The tag byte before a reference to a string already read.
const TAG_REF: u8 = 0x11;
/// Values longer than this are not strings we can read.
const MAX_VALUE: usize = 512;

/// One token of the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A tagged text value.
    Text(String),
    /// A tagged URL value.
    Url(String),
    /// A bare key or symbol (`game_tile`, `Final`).
    Symbol(String),
    /// A reference to a string already read.
    Ref(u32),
}

/// Whether a byte can appear in a bare key or symbol.
fn symbol_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || byte == b'_'
        || byte == b'-'
        || byte == b'.'
        || byte == b' '
        || byte == b'/'
}

/// The tokens of a frame payload, in document order.
///
/// Tagged values are trusted by their tag; a bare string is only read when it
/// is word-shaped and at most `MAX_VALUE` bytes, which keeps the frame's
/// binary (hashes, flags) from reading as text.
fn tokens(bytes: &[u8]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let tag = bytes[at];
        if (tag == TAG_TEXT || tag == TAG_URL) && at + 2 <= bytes.len() {
            let len = bytes[at + 1] as usize;
            let start = at + 2;
            if len > 0
                && len <= MAX_VALUE
                && start + len <= bytes.len()
                && bytes[start..start + len]
                    .iter()
                    .all(|byte| (0x20..0x7f).contains(byte))
            {
                let text = String::from_utf8_lossy(&bytes[start..start + len]).into_owned();
                out.push(if tag == TAG_URL {
                    Token::Url(text)
                } else {
                    Token::Text(text)
                });
                at = start + len;
                continue;
            }
        }
        if tag == TAG_REF {
            // A varint follows the tag.
            let mut value: u32 = 0;
            let mut shift = 0;
            let mut next = at + 1;
            while next < bytes.len() && shift < 32 {
                let byte = bytes[next];
                value |= u32::from(byte & 0x7f) << shift;
                shift += 7;
                next += 1;
                if byte & 0x80 == 0 {
                    break;
                }
            }
            out.push(Token::Ref(value));
            at = next;
            continue;
        }
        if (1..=0x40).contains(&tag) {
            let len = tag as usize;
            let start = at + 1;
            if start + len <= bytes.len()
                && bytes[start..start + len].iter().copied().all(symbol_byte)
            {
                let text = String::from_utf8_lossy(&bytes[start..start + len]).into_owned();
                out.push(Token::Symbol(text));
                at = start + len;
                continue;
            }
        }
        at += 1;
    }
    out
}

/// The teams' abbreviations are two to four capital letters or digits.
fn is_abbreviation(text: &str) -> bool {
    (2..=4).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_uppercase())
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// A score is one or two digits.
fn as_score(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > 2 || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A kick-off time ("9:00 PM", "21:00").
fn is_time(text: &str) -> bool {
    text.find(':').is_some_and(|colon| {
        (1..=2).contains(&colon)
            && text[..colon].chars().all(|c| c.is_ascii_digit())
            && text[colon + 1..].starts_with(|c: char| c.is_ascii_digit())
    })
}

fn is_live_status(status: &str) -> bool {
    status.eq_ignore_ascii_case("live") || status.eq_ignore_ascii_case("in progress")
}

/// The frame's game status is `Scheduled`, while its companion tile supplies
/// the user-facing day (for example `Today`) before the kick-off time.
fn is_schedule_label(text: &str) -> bool {
    matches!(text, "Today" | "Tomorrow")
}

/// The match ids are long decimal strings.
fn is_match_id(text: &str) -> bool {
    text.len() >= 16 && text.chars().all(|c| c.is_ascii_digit())
}

/// The text of a token when it is one.
fn token_text(token: &Token) -> Option<&str> {
    match token {
        Token::Text(text) | Token::Symbol(text) => Some(text),
        _ => None,
    }
}

/// Decodes the sports tiles of a frame payload.
///
/// A tile starts at an `element` / `game_tile` pair and runs to the next
/// `element`. Inside it the reader takes the status and match id from their
/// keys, then reads each team row as a crest, an abbreviation and the score
/// that follows it. A frame that carries no tiles decodes to nothing.
#[expect(
    clippy::too_many_lines,
    reason = "walk and merge the Jetfuel game tiles in wire order"
)]
pub fn decode_sports(bytes: &[u8]) -> Vec<JetfuelGame> {
    let tokens = tokens(bytes);
    let mut games = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let starts_tile = tokens.get(index) == Some(&Token::Symbol("element".into()))
            && tokens.get(index + 1) == Some(&Token::Symbol("game_tile".into()));
        if !starts_tile {
            index += 1;
            continue;
        }
        index += 2;
        let mut game = JetfuelGame::default();
        while index < tokens.len() {
            if tokens.get(index) == Some(&Token::Symbol("element".into())) {
                break;
            }
            match &tokens[index] {
                Token::Symbol(key) if key == "game_status" => {
                    if let Some(text) = tokens.get(index + 1).and_then(token_text) {
                        text.clone_into(&mut game.status);
                    }
                    index += 2;
                    continue;
                }
                Token::Symbol(key) if key == "position" => {
                    let mut probe = index + 1;
                    while probe < tokens.len().min(index + 4) {
                        if let Some(text) = token_text(&tokens[probe])
                            && is_match_id(text)
                        {
                            text.clone_into(&mut game.id);
                            break;
                        }
                        probe += 1;
                    }
                    index += 1;
                    continue;
                }
                Token::Url(url) => {
                    // A crest opens a team row: the abbreviation follows it.
                    if let Some(Token::Text(name)) = tokens.get(index + 1)
                        && is_abbreviation(name)
                    {
                        let score = tokens
                            .get(index + 2)
                            .and_then(|token| token_text(token).and_then(as_score));
                        game.teams.push(JetfuelTeam {
                            name: name.clone(),
                            score,
                            logo: Some(url.clone()),
                        });
                        index += 2;
                        continue;
                    }
                }
                Token::Text(text) if is_time(text) && game.time.is_none() => {
                    if is_live_status(&game.status) {
                        game.clock = Some(text.clone());
                    } else {
                        game.time = Some(text.clone());
                    }
                }
                Token::Text(text)
                    if is_schedule_label(text)
                        && (game.status.is_empty() || game.status == "Scheduled") =>
                {
                    text.clone_into(&mut game.status);
                }
                _ => {}
            }
            index += 1;
        }
        if !game.teams.is_empty() || !game.id.is_empty() {
            games.push(game);
        }
    }
    // Each card is two tiles: the game's own (status, position, id) and the
    // one that carries its team rows. They merge into one card here.
    let mut merged: Vec<JetfuelGame> = Vec::new();
    for game in games {
        match merged.last_mut() {
            Some(previous) if previous.teams.is_empty() && !game.teams.is_empty() => {
                previous.teams = game.teams;
                if is_live_status(&previous.status) {
                    previous.clock = previous.clock.take().or(game.clock).or(game.time);
                } else {
                    previous.time = previous.time.take().or(game.time);
                    previous.clock = previous.clock.take().or(game.clock);
                }
                if previous.status == "Scheduled" && is_schedule_label(&game.status) {
                    previous.status = game.status;
                }
            }
            _ => merged.push(game),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::{JetfuelGame, JetfuelTeam, decode_sports};

    /// A bare key or symbol: its length, then its bytes.
    fn symbol(text: &str) -> Vec<u8> {
        let len = u8::try_from(text.len()).unwrap_or_default();
        let mut out = vec![len];
        out.extend_from_slice(text.as_bytes());
        out
    }

    /// A tagged value: its tag, its length, then its bytes.
    fn value(tag: u8, text: &str) -> Vec<u8> {
        let len = u8::try_from(text.len()).unwrap_or_default();
        let mut out = vec![tag, len];
        out.extend_from_slice(text.as_bytes());
        out
    }

    fn text(text: &str) -> Vec<u8> {
        value(0x00, text)
    }

    fn url(text: &str) -> Vec<u8> {
        value(0x0b, text)
    }

    /// A game's own tile: status, position and the match id.
    fn header(status: &str, id: &str) -> Vec<u8> {
        let mut out = symbol("element");
        out.extend(symbol("game_tile"));
        out.extend(symbol("game_status"));
        out.extend(symbol(status));
        out.extend(symbol("position"));
        out.extend(symbol("0"));
        out.extend(text(id));
        out
    }

    /// The tile that carries a card's team rows.
    fn teams(rows: &[(&str, &str, Option<&str>)]) -> Vec<u8> {
        let mut out = symbol("element");
        out.extend(symbol("game_tile"));
        for (crest, name, score) in rows {
            out.extend(url(crest));
            out.extend(text(name));
            if let Some(score) = score {
                out.extend(text(score));
            }
        }
        out
    }

    #[test]
    fn a_finished_tile_reads_its_status_teams_crests_and_scores() {
        let mut payload = header("Final", "123456789012345678");
        payload.extend(teams(&[
            ("https://example.test/crest-a.png", "ZZZ", Some("2")),
            ("https://example.test/crest-b.png", "QQQ", Some("1")),
        ]));
        let games = decode_sports(&payload);
        assert_eq!(
            games,
            vec![JetfuelGame {
                status: "Final".into(),
                time: None,
                clock: None,
                id: "123456789012345678".into(),
                teams: vec![
                    JetfuelTeam {
                        name: "ZZZ".into(),
                        score: Some(2),
                        logo: Some("https://example.test/crest-a.png".into()),
                    },
                    JetfuelTeam {
                        name: "QQQ".into(),
                        score: Some(1),
                        logo: Some("https://example.test/crest-b.png".into()),
                    },
                ],
            }]
        );
    }

    #[test]
    fn a_scheduled_tile_keeps_its_time_and_omits_scores() {
        let mut payload = header("Scheduled", "876543210987654321");
        payload.extend(text("9:00 PM"));
        payload.extend(teams(&[
            ("https://example.test/crest-a.png", "ZZZ", None),
            ("https://example.test/crest-b.png", "QQQ", None),
        ]));
        let games = decode_sports(&payload);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].status, "Scheduled");
        assert_eq!(games[0].time.as_deref(), Some("9:00 PM"));
        assert_eq!(games[0].clock, None);
        assert_eq!(games[0].id, "876543210987654321");
        assert!(games[0].teams.iter().all(|team| team.score.is_none()));
        assert_eq!(games[0].teams.len(), 2);
    }

    #[test]
    fn anonymized_live_and_scheduled_tiles_keep_the_header_clock() {
        let mut live = header("Live", "111111111111111111");
        live.extend(symbol("element"));
        live.extend(symbol("game_tile"));
        live.extend(text("72:15"));
        live.extend(url("https://example.test/a.png"));
        live.extend(text("AAA"));
        live.extend(text("1"));
        let live = decode_sports(&live);
        assert_eq!(live[0].status, "Live");
        assert_eq!(live[0].clock.as_deref(), Some("72:15"));
        assert_eq!(live[0].time, None);

        let mut scheduled = header("Scheduled", "222222222222222222");
        scheduled.extend(symbol("element"));
        scheduled.extend(symbol("game_tile"));
        scheduled.extend(text("Today"));
        scheduled.extend(text("8:30 PM"));
        scheduled.extend(url("https://example.test/b.png"));
        scheduled.extend(text("BBB"));
        let scheduled = decode_sports(&scheduled);
        assert_eq!(scheduled[0].status, "Today");
        assert_eq!(scheduled[0].time.as_deref(), Some("8:30 PM"));
        assert_eq!(scheduled[0].clock, None);
    }

    #[test]
    fn a_frame_without_tiles_decodes_to_nothing() {
        // A section header with no game tile after it, and a binary prefix
        // that must not read as strings.
        let mut payload = vec![0xff, 0x00, 0x01, 0xfe, 0x80];
        payload.extend(symbol("section"));
        payload.extend(symbol("league_games"));
        assert_eq!(decode_sports(&payload), Vec::<JetfuelGame>::new());
        assert_eq!(decode_sports(&[]), Vec::<JetfuelGame>::new());
    }

    #[test]
    fn two_tiles_keep_their_own_cards() {
        let mut payload = header("Final", "111111111111111111");
        payload.extend(teams(&[("https://example.test/a.png", "AAA", Some("0"))]));
        payload.extend(header("Final", "222222222222222222"));
        payload.extend(teams(&[("https://example.test/b.png", "BBB", Some("3"))]));
        let games = decode_sports(&payload);
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].id, "111111111111111111");
        assert_eq!(games[0].teams[0].name, "AAA");
        assert_eq!(games[1].id, "222222222222222222");
        assert_eq!(games[1].teams[0].score, Some(3));
    }
}
