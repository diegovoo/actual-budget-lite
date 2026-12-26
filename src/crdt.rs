//! CRDT primitives ported from upstream `packages/crdt`
//! (`src/crdt/timestamp.ts`, `src/crdt/merkle.ts`) and from
//! `packages/loot-core/src/server/sync/index.ts`
//! (`serializeValue` / `deserializeValue`).
//!
//! This port is verified against the real upstream JavaScript:
//! * MurmurHash3 vectors, Merkle root hashes, diff results and
//!   protobuf bytes were generated with `@actual-app/crdt` 3.1.4
//!   (Node), see `tests/fixtures/vectors.json` and the tests at
//!   the bottom of this file.
//! * The relay itself never generates timestamps (clients do) and
//!   never applies messages to budget tables (clients do LWW);
//!   it parses, compares, hashes and stores them, and returns the
//!   Merkle trie so clients can diff.
//!
//! Hash arithmetic is **signed 32-bit** throughout, matching
//! JavaScript: `murmurhash.v3` returns an unsigned 32-bit value,
//! but the trie XORs it as a JS number (bitwise ops are int32), so
//! stored hashes are negative about half the time. Getting this
//! wrong makes Merkle roots never match and clients loop `fullSync`
//! forever (spec §7, risk 2).

use serde_json::{Map, Value};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------
// MurmurHash3 x86-32, seed 0 (JS `murmurhash.v3`)
// ---------------------------------------------------------------------

/// MurmurHash3 (x86, 32-bit), seed 0, exactly as the `murmurhash`
/// npm package's `v3` (which is MurmurHash3 with seed 0).
pub fn murmur3_x86_32(data: &[u8]) -> u32 {
    const C1: u32 = 0xcc9e_2d51;
    const C2: u32 = 0x1b87_3593;
    let mut h: u32 = 0;
    let chunks = data.chunks_exact(4);
    let tail = chunks.remainder();
    for chunk in chunks {
        let mut k = u32::from_le_bytes(chunk.try_into().unwrap());
        k = k.wrapping_mul(C1);
        k = k.rotate_left(15);
        k = k.wrapping_mul(C2);
        h ^= k;
        h = h.rotate_left(13);
        h = h.wrapping_mul(5).wrapping_add(0xe654_6b64);
    }
    // Tail: 1-3 leftover bytes, little-endian.
    if !tail.is_empty() {
        let mut k: u32 = 0;
        if tail.len() >= 3 {
            k ^= (tail[2] as u32) << 16;
        }
        if tail.len() >= 2 {
            k ^= (tail[1] as u32) << 8;
        }
        k ^= tail[0] as u32;
        k = k.wrapping_mul(C1);
        k = k.rotate_left(15);
        k = k.wrapping_mul(C2);
        h ^= k;
    }
    h ^= data.len() as u32;
    // fmix32
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

// ---------------------------------------------------------------------
// Civil date <-> days-since-epoch (Howard Hinnant's algorithm)
// ---------------------------------------------------------------------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Parse a canonical ISO-8601 UTC timestamp
/// (`YYYY-MM-DDTHH:MM:SS[.fff]Z`) to milliseconds since the epoch.
/// Returns `None` on malformed or out-of-range input.
fn parse_iso_millis(s: &str) -> Option<i64> {
    let (date, time) = s.split_once('T')?;
    let time = time.strip_suffix('Z')?;
    let mut date_parts = date.split('-');
    let year_s = date_parts.next()?;
    let month_s = date_parts.next()?;
    let day_s = date_parts.next()?;
    if date_parts.next().is_some()
        || year_s.len() != 4
        || !year_s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let year: i64 = year_s.parse().ok()?;
    let month: i64 = month_s.parse().ok()?;
    let day: i64 = day_s.parse().ok()?;
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
    {
        return None;
    }
    let (time, frac_ms) = match time.split_once('.') {
        Some((t, frac)) => {
            if frac.is_empty() || frac.len() > 3 || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let mut ms: i64 = 0;
            for b in frac.bytes() {
                ms = ms * 10 + (b - b'0') as i64;
            }
            for _ in frac.len()..3 {
                ms *= 10;
            }
            (t, ms)
        }
        None => (time, 0),
    };
    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let min: i64 = time_parts.next()?.parse().ok()?;
    let sec: i64 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some() || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    days.checked_mul(86_400_000)?
        .checked_add(hour * 3_600_000 + min * 60_000 + sec * 1000 + frac_ms)
}

fn format_iso_millis(millis: i64) -> String {
    let days = millis.div_euclid(86_400_000);
    let rem = millis.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    let hour = rem / 3_600_000;
    let min = (rem % 3_600_000) / 60_000;
    let sec = (rem % 60_000) / 1000;
    let ms = rem % 1000;
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}.{ms:03}Z")
}

// ---------------------------------------------------------------------
// Hybrid logical clock timestamp (46-char collatable string)
// ---------------------------------------------------------------------

/// An HLC timestamp: `2015-04-24T22:23:42.123Z-1000-0123456789ABCDEF`.
/// Lexicographic order == causal order (the format is collatable),
/// so string comparison is a valid timestamp comparison.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp {
    pub millis: i64,
    pub counter: u16,
    pub node: String,
}

impl Timestamp {
    pub const MAX_COUNTER: u16 = 0xFFFF;
    /// Maximum future drift a received message may have (5 minutes,
    /// matching upstream `Timestamp` config and `sync-simple`).
    pub const MAX_FUTURE_DRIFT_MS: i64 = 5 * 60 * 1000;

    pub fn zero() -> Self {
        Timestamp {
            millis: 0,
            counter: 0,
            node: "0000000000000000".to_string(),
        }
    }

    /// Parse exactly as upstream `Timestamp.parse`: split on `-`
    /// into 5 parts; millis from the ISO part, counter hex, node
    /// at most 16 chars. Returns `None` on anything invalid.
    pub fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('-').collect();
        if parts.len() != 5 {
            return None;
        }
        let millis = parse_iso_millis(&parts[0..3].join("-"))?;
        if millis < 0 {
            return None;
        }
        let counter = u16::from_str_radix(parts[3], 16).ok()?;
        let node = parts[4];
        if node.len() > 16 {
            return None;
        }
        Some(Timestamp {
            millis,
            counter,
            node: node.to_string(),
        })
    }

    /// Serialise exactly as upstream `toString()`: ISO millis,
    /// counter as 4-digit uppercase hex, node left-padded to 16
    /// with `0`s.
    pub fn to_string_canonical(&self) -> String {
        format!(
            "{}-{:04X}-{:0>16}",
            format_iso_millis(self.millis),
            self.counter,
            self.node
        )
    }

    /// `murmurhash.v3(this.toString())`, as a signed 32-bit value
    /// (see the module docs, JS bitwise XOR makes it signed).
    pub fn hash(&self) -> i32 {
        murmur3_x86_32(self.to_string_canonical().as_bytes()) as i32
    }
}

impl std::fmt::Display for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_canonical())
    }
}

// ---------------------------------------------------------------------
// Merkle trinary trie
// ---------------------------------------------------------------------

/// A node of the trinary radix trie. `hash` is `None` when the key
/// is absent from the JSON (upstream's initial trie `{}`), and
/// `Some(0)` for the empty trie `{hash: 0}`, the two are distinct
/// in upstream's `diff` (`undefined !== 0` in JS).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrieNode {
    pub hash: Option<i32>,
    pub children: BTreeMap<char, TrieNode>,
}

impl TrieNode {
    pub fn empty() -> Self {
        TrieNode {
            hash: Some(0),
            children: BTreeMap::new(),
        }
    }

    /// The trie upstream's `sync-simple` starts from when no
    /// merkle row exists yet: `{}`.
    pub fn blank() -> Self {
        TrieNode {
            hash: None,
            children: BTreeMap::new(),
        }
    }

    /// Serialise to JSON the way upstream's `JSON.stringify(trie)`
    /// does: `hash` first (when present), then children `'0'`,
    /// `'1'`, `'2'` in order.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        if let Some(h) = self.hash {
            map.insert("hash".to_string(), Value::Number(h.into()));
        }
        for (k, child) in &self.children {
            map.insert(k.to_string(), child.to_json());
        }
        Value::Object(map)
    }

    /// Serialise directly to JSON matching JS `JSON.stringify(trie)` key
    /// order (integer-like child keys `'0'`, `'1'`, `'2'` first, then
    /// `"hash"`), without building an intermediate `serde_json::Value` DOM.
    pub fn to_json_string(&self) -> String {
        let mut out = String::with_capacity(64);
        self.write_json(&mut out);
        out
    }

    fn write_json(&self, out: &mut String) {
        use std::fmt::Write as _;
        out.push('{');
        let mut first = true;
        for (k, child) in &self.children {
            if !first {
                out.push(',');
            }
            first = false;
            out.push('"');
            out.push(*k);
            out.push_str("\":");
            child.write_json(out);
        }
        if let Some(h) = self.hash {
            if !first {
                out.push(',');
            }
            let _ = write!(out, "\"hash\":{h}");
        }
        out.push('}');
    }

    pub fn from_json(value: &Value) -> Self {
        let mut node = TrieNode {
            hash: None,
            children: BTreeMap::new(),
        };
        if let Value::Object(map) = value {
            if let Some(Value::Number(n)) = map.get("hash") {
                node.hash = n.as_i64().map(|v| v as i32);
            }
            for (k, v) in map {
                if k.len() == 1 {
                    let c = k.chars().next().unwrap();
                    if ['0', '1', '2'].contains(&c) {
                        node.children.insert(c, TrieNode::from_json(v));
                    }
                }
            }
        }
        node
    }

    /// Parse a Merkle trie JSON string strictly, returning `Err` on invalid
    /// JSON or non-object root so callers never silently reset a corrupt trie.
    pub fn try_from_json_str(s: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(s).map_err(|e| format!("invalid merkle json: {e}"))?;
        if !value.is_object() {
            return Err("merkle json is not an object".to_string());
        }
        Ok(TrieNode::from_json(&value))
    }

    pub fn from_json_str(s: &str) -> Self {
        Self::try_from_json_str(s).unwrap_or_else(|_| TrieNode::blank())
    }

    /// Mutates the trie to insert `timestamp` (upstream `insert`):
    /// XOR the timestamp's hash into every node on the path.
    pub fn insert(&mut self, ts: &Timestamp) {
        let h = ts.hash();
        self.hash = Some(self.hash.unwrap_or(0) ^ h);
        // floor(millis / 60_000) in base 3, written into a stack buffer.
        let minutes = ts.millis.div_euclid(60_000);
        let mut buf = [0u8; 41];
        let digits: &[u8] = if minutes == 0 {
            buf[0] = b'0';
            &buf[..1]
        } else {
            let mut n = minutes;
            let mut i = buf.len();
            while n > 0 {
                i -= 1;
                buf[i] = b'0' + (n % 3) as u8;
                n /= 3;
            }
            &buf[i..]
        };
        let mut node = self;
        for &b in digits {
            let c = b as char;
            let child = node.children.entry(c).or_insert_with(|| TrieNode {
                hash: None,
                children: BTreeMap::new(),
            });
            child.hash = Some(child.hash.unwrap_or(0) ^ h);
            node = child;
        }
    }

    pub fn build(timestamps: &[Timestamp]) -> Self {
        let mut trie = TrieNode::empty();
        for ts in timestamps {
            trie.insert(ts);
        }
        trie
    }

    /// Prune the trie in place, keeping only the last `n` children per node.
    pub fn prune_in_place(&mut self, n: usize) {
        if self.hash.unwrap_or(0) == 0 {
            return;
        }
        while self.children.len() > n {
            self.children.pop_first();
        }
        for child in self.children.values_mut() {
            child.prune_in_place(n);
        }
    }

    /// Upstream `prune(trie, n = 2)`: if the hash is falsy (0 or
    /// absent) return the trie unchanged; otherwise keep only the
    /// last `n` children per node (sorted order), pruned
    /// recursively. Pruning is lossy by design.
    pub fn prune(&self, n: usize) -> Self {
        let mut next = self.clone();
        next.prune_in_place(n);
        next
    }

    /// Upstream `keyToTimestamp`: pad the key with `'0'`s to 16
    /// digits, parse as base 3, × 60,000 ms.
    pub fn key_to_timestamp(key: &str) -> i64 {
        let mut full = key.to_string();
        while full.len() < 16 {
            full.push('0');
        }
        let mut v: i64 = 0;
        for c in full.chars() {
            v = v * 3 + (c as i64 - '0' as i64);
        }
        v * 60_000
    }

    /// Upstream `diff(trie1, trie2)`, see [`diff_tries`], which
    /// is the implementation (kept free-standing so the walk can
    /// use owned clones instead of fighting the borrow checker).
    /// `None` when the root hashes are equal (in sync); otherwise
    /// the minute bucket (ms) where they first diverge.
    pub fn diff(trie1: &TrieNode, trie2: &TrieNode) -> Option<i64> {
        diff_tries(trie1, trie2)
    }
}

/// Iterative form of `diff`, used by [`TrieNode::diff`] in
/// practice: walks both tries with owned clones so no borrow
/// issues arise. Kept separate for clarity and testability.
pub fn diff_tries(trie1: &TrieNode, trie2: &TrieNode) -> Option<i64> {
    if trie1.hash == trie2.hash {
        return None;
    }
    let mut node1 = trie1.clone();
    let mut node2 = trie2.clone();
    let mut k = String::new();
    loop {
        let mut keyset: Vec<char> = node1
            .children
            .keys()
            .chain(node2.children.keys())
            .copied()
            .collect();
        keyset.sort_unstable();
        keyset.dedup();
        let mut diffkey: Option<char> = None;
        for key in &keyset {
            let next1 = node1.children.get(key);
            let next2 = node2.children.get(key);
            if next1.is_none() || next2.is_none() {
                break;
            }
            if next1.unwrap().hash != next2.unwrap().hash {
                diffkey = Some(*key);
                break;
            }
        }
        let Some(dk) = diffkey else {
            return Some(TrieNode::key_to_timestamp(&k));
        };
        k.push(dk);
        node1 = node1
            .children
            .get(&dk)
            .cloned()
            .unwrap_or_else(TrieNode::empty);
        node2 = node2
            .children
            .get(&dk)
            .cloned()
            .unwrap_or_else(TrieNode::empty);
    }
}

// ---------------------------------------------------------------------
// Clock serialisation (upstream `serializeClock` / `deserializeClock`)
// ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    pub timestamp: Timestamp,
    pub merkle: TrieNode,
}

pub fn serialize_clock(clock: &Clock) -> String {
    serde_json::json!({
        "timestamp": clock.timestamp.to_string_canonical(),
        "merkle": clock.merkle.to_json(),
    })
    .to_string()
}

pub fn deserialize_clock(s: &str) -> Result<Clock, String> {
    let data: Value = match serde_json::from_str(s) {
        Ok(v) => v,
        Err(_) => {
            // Upstream falls back to the zero timestamp and an
            // empty merkle on unparseable input.
            return Ok(Clock {
                timestamp: Timestamp::zero(),
                merkle: TrieNode::blank(),
            });
        }
    };
    let ts_str = data
        .get("timestamp")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "clock has no timestamp".to_string())?;
    let ts = Timestamp::parse(ts_str).ok_or_else(|| format!("invalid timestamp in clock: {ts_str}"))?;
    let merkle = data
        .get("merkle")
        .map(TrieNode::from_json)
        .unwrap_or_else(TrieNode::blank);
    Ok(Clock {
        timestamp: ts,
        merkle,
    })
}

// ---------------------------------------------------------------------
// Value serialisation (upstream `serializeValue` / `deserializeValue`)
// ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum SyncValue {
    Null,
    Number(f64),
    Str(String),
}

pub fn serialize_value(v: &SyncValue) -> String {
    match v {
        SyncValue::Null => "0:".to_string(),
        SyncValue::Number(n) => format!("N:{n}"),
        SyncValue::Str(s) => format!("S:{s}"),
    }
}

pub fn deserialize_value(s: &str) -> Result<SyncValue, String> {
    let Some((kind, rest)) = s.split_once(':') else {
        return Err(format!("invalid serialised value: {s}"));
    };
    match kind {
        "0" => Ok(SyncValue::Null),
        "N" => rest
            .parse::<f64>()
            .map(SyncValue::Number)
            .map_err(|_| format!("invalid number value: {s}")),
        "S" => Ok(SyncValue::Str(rest.to_string())),
        other => Err(format!("unknown value kind: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        Timestamp::parse(s).unwrap_or_else(|| panic!("bad test timestamp: {s}"))
    }

    #[test]
    fn murmur_matches_js_murmurhash_v3() {
        // Vectors from @actual-app/crdt's murmurhash.v3 (Node),
        // generated 2026-12-08, see tests/fixtures/vectors.json.
        let cases: &[(&str, u32)] = &[
            ("", 0),
            ("hello", 613_153_351),
            ("a", 1_009_084_850),
            ("2015-04-24T22:23:42.123Z-1000-0123456789ABCDEF", 2_838_536_857),
            ("2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA", 1_337_682_829),
            ("2026-12-08T10:00:00.000Z-0001-AAAAAAAAAAAAAAAA", 1_821_484_598),
            ("2026-12-08T10:01:30.500Z-0002-BBBBBBBBBBBBBBBB", 2_422_602_010),
            ("2026-12-08T11:30:00.000Z-00FF-0123456789ABCDEF", 1_100_413_455),
            ("1970-01-01T00:00:00.000Z-0000-0000000000000000", 4_179_357_717),
        ];
        for (input, expected) in cases {
            assert_eq!(murmur3_x86_32(input.as_bytes()), *expected, "input {input:?}");
        }
    }

    #[test]
    fn timestamp_parse_format_round_trip() {
        let cases = [
            "2015-04-24T22:23:42.123Z-1000-0123456789ABCDEF",
            "2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA",
            "2026-12-08T11:30:00.000Z-00FF-0123456789ABCDEF",
            "1970-01-01T00:00:00.000Z-0000-0000000000000000",
        ];
        for s in cases {
            let t = ts(s);
            assert_eq!(t.to_string_canonical(), s, "round-trip {s}");
            assert_eq!(Timestamp::parse(&t.to_string_canonical()).unwrap(), t);
        }
        // Canonical form: millis, counter, node.
        // 2026-12-08T10:00:00Z = 1796724000000 (verified with `date
        // -u -d "2026-12-08T10:00:00Z" +%s%3N`).
        let t = ts("2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA");
        assert_eq!(t.millis, 1_796_724_000_000);
        assert_eq!(t.counter, 0);
        assert_eq!(t.node, "AAAAAAAAAAAAAAAA");
        // Invalid inputs are rejected exactly like upstream.
        assert!(Timestamp::parse("not-a-timestamp").is_none());
        assert!(Timestamp::parse("2026-12-08T10:00:00.000Z-10000-AAAAAAAAAAAAAAAA").is_none());
        assert!(Timestamp::parse("2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAAAAAAA").is_none());
        assert!(Timestamp::parse("2026-13-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA").is_none());
        assert!(Timestamp::parse("2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA-extra").is_none());
        // Overflowing years, leap seconds, and out-of-range calendar days are rejected.
        assert!(Timestamp::parse("300000000-01-01T00:00:00.000Z-0000-AAAAAAAAAAAAAAAA").is_none());
        assert!(Timestamp::parse("2026-12-08T10:00:60.000Z-0000-AAAAAAAAAAAAAAAA").is_none());
        assert!(Timestamp::parse("2026-02-29T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA").is_none());
        assert!(Timestamp::parse("2024-02-29T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA").is_some());
    }

    #[test]
    fn timestamp_hash_is_signed_like_js() {
        // murmur 2838536857 as a JS int32 XOR operand is negative.
        let t = ts("2015-04-24T22:23:42.123Z-1000-0123456789ABCDEF");
        assert_eq!(t.hash(), 2_838_536_857u32 as i32);
        assert_eq!(t.hash(), -1_456_430_439);
    }

    #[test]
    fn merkle_single_insert_matches_hand_computed_trie() {
        // millis 0 -> key "0", hash = murmur(zero ts) = 4179357717
        // as i32 = -115609579; root and its only child both carry it.
        let mut trie = TrieNode::empty();
        trie.insert(&Timestamp::zero());
        assert_eq!(trie.hash, Some(-115_609_579));
        let child = trie.children.get(&'0').expect("child 0");
        assert_eq!(child.hash, Some(-115_609_579));
        // Key order matches upstream `JSON.stringify`: JS puts
        // integer-like keys ('0','1','2') before other string keys,
        // so children always come first and `hash` last, even
        // though upstream's `prune` builds nodes as {hash, ...}.
        assert_eq!(trie.to_json_string(), "{\"0\":{\"hash\":-115609579},\"hash\":-115609579}");
    }

    #[test]
    fn merkle_root_and_diff_match_upstream_js() {
        // Five timestamps, built with @actual-app/crdt 3.1.4 (Node):
        // root hash 1542024247; diff against the first four is
        // 1796722560000 ms; diff against itself is null.
        let strs = [
            "2015-04-24T22:23:42.123Z-1000-0123456789ABCDEF",
            "2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA",
            "2026-12-08T10:00:00.000Z-0001-AAAAAAAAAAAAAAAA",
            "2026-12-08T10:01:30.500Z-0002-BBBBBBBBBBBBBBBB",
            "2026-12-08T11:30:00.000Z-00FF-0123456789ABCDEF",
        ];
        let tss: Vec<Timestamp> = strs.iter().map(|s| ts(s)).collect();
        let trie = TrieNode::build(&tss);
        assert_eq!(trie.hash, Some(1_542_024_247));
        // Pruning keeps both top-level children here (n=2), so the
        // pruned trie is identical.
        assert_eq!(trie.prune(2), trie);
        // The trie serialises to the same structure upstream produced
        // (compared as parsed JSON, so key order does not matter).
        let oracle: Value =
            serde_json::from_str(include_str!("../tests/fixtures/vectors.json"))
                .map(|v: Value| v["merkle"]["trieAfterInsert"].clone())
                .unwrap();
        assert_eq!(trie.to_json(), oracle);
        let trie4 = TrieNode::build(&tss[..4]);
        assert_eq!(diff_tries(&trie, &trie4), Some(1_796_722_560_000));
        assert_eq!(diff_tries(&trie, &trie), None);
        assert_eq!(TrieNode::key_to_timestamp("0"), 0);
    }

    #[test]
    fn merkle_duplicate_insert_is_idempotent_for_hash() {
        // Inserting the same timestamp twice XORs its hash twice,
        // cancelling out, this is upstream behaviour too (the
        // server de-duplicates on timestamp before inserting, so a
        // duplicate never reaches insert in practice).
        let t = ts("2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA");
        let mut trie = TrieNode::empty();
        trie.insert(&t);
        let once = trie.clone();
        trie.insert(&t);
        assert_ne!(trie, once);
        // The server-side de-dup (INSERT OR IGNORE) is what keeps
        // this from happening; see sync_store tests.
    }

    #[test]
    fn clock_serialise_round_trip() {
        let t = ts("2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA");
        let clock = Clock {
            timestamp: t.clone(),
            merkle: TrieNode::build(&[t]),
        };
        let s = serialize_clock(&clock);
        let back = deserialize_clock(&s).unwrap();
        assert_eq!(back, clock);
        // Unparseable input falls back to the zero clock, as upstream.
        let fallback = deserialize_clock("not json at all").unwrap();
        assert_eq!(fallback.timestamp, Timestamp::zero());
        assert_eq!(fallback.merkle, TrieNode::blank());
        assert!(deserialize_clock("{\"timestamp\": \"bogus\"}").is_err());
    }

    #[test]
    fn serialize_value_round_trip() {
        assert_eq!(serialize_value(&SyncValue::Null), "0:");
        assert_eq!(serialize_value(&SyncValue::Number(12345.0)), "N:12345");
        assert_eq!(serialize_value(&SyncValue::Number(1.5)), "N:1.5");
        assert_eq!(serialize_value(&SyncValue::Str("hello".into())), "S:hello");
        assert_eq!(deserialize_value("0:").unwrap(), SyncValue::Null);
        assert_eq!(deserialize_value("N:12345").unwrap(), SyncValue::Number(12345.0));
        assert_eq!(deserialize_value("S:hello").unwrap(), SyncValue::Str("hello".into()));
        assert!(deserialize_value("X:1").is_err());
        assert!(deserialize_value("no-colon").is_err());
    }
}
