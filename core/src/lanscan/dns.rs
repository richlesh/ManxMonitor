//! Just enough of the DNS wire format (RFC 1035) for the LAN scan: PTR
//! queries to a DNS server and to mDNS (RFC 6762), and reading the answers.

use std::net::{Ipv4Addr, Ipv6Addr};

pub const TYPE_A: u16 = 1;
pub const TYPE_PTR: u16 = 12;
pub const TYPE_TXT: u16 = 16;
pub const TYPE_AAAA: u16 = 28;
pub const TYPE_SRV: u16 = 33;

/// The reverse-lookup name of an address: `1.1.0.10.in-addr.arpa`.
pub fn reverse_name(ip: Ipv4Addr) -> String {
    let [a, b, c, d] = ip.octets();
    format!("{d}.{c}.{b}.{a}.in-addr.arpa")
}

/// The address a reverse name stands for, if it is one.
pub fn ip_of_reverse(name: &str) -> Option<Ipv4Addr> {
    let rest = name.trim_end_matches('.').strip_suffix(".in-addr.arpa")?;
    let p: Vec<u8> = rest
        .split('.')
        .map(|x| x.parse().ok())
        .collect::<Option<_>>()?;
    (p.len() == 4).then(|| Ipv4Addr::new(p[3], p[2], p[1], p[0]))
}

fn push_name(out: &mut Vec<u8>, name: &str) {
    for label in name.trim_end_matches('.').split('.') {
        let bytes = label.as_bytes();
        out.push(bytes.len().min(63) as u8);
        out.extend_from_slice(&bytes[..bytes.len().min(63)]);
    }
    out.push(0);
}

/// A query packet for `questions` (name, type), recursion desired.
pub fn query(id: u16, questions: &[(&str, u16)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + questions.len() * 32);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&0x0100u16.to_be_bytes()); // RD
    out.extend_from_slice(&(questions.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for (name, kind) in questions {
        push_name(&mut out, name);
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes()); // IN
    }
    out
}

/// What a record says, for the types the scan reads.
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    A(Ipv4Addr),
    Aaaa(Ipv6Addr),
    Ptr(String),
    /// `key=value` strings.
    Txt(Vec<String>),
    Srv {
        port: u16,
        target: String,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub name: String,
    pub data: Data,
}

/// A parsed reply: its id and every answer, authority and additional record.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub id: u16,
    pub records: Vec<Record>,
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn u16(&mut self) -> Option<u16> {
        let b = self.buf.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let b = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A name at the current position, following compression pointers.
    fn name(&mut self) -> Option<String> {
        let (name, end) = name_at(self.buf, self.pos)?;
        self.pos = end;
        Some(name)
    }
}

/// The name starting at `pos`, and where it ends in the packet.
fn name_at(buf: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    for _ in 0..128 {
        let len = *buf.get(pos)? as usize;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(pos + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let low = *buf.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = ((len & 0x3F) << 8) | low;
            continue;
        }
        let label = buf.get(pos + 1..pos + 1 + len)?;
        labels.push(String::from_utf8_lossy(label).into_owned());
        pos += 1 + len;
    }
    None // a pointer loop
}

/// Read a reply. Malformed packets give `None`; records of other types are
/// kept as [`Data::Other`].
pub fn parse(buf: &[u8]) -> Option<Reply> {
    let mut r = Reader { buf, pos: 0 };
    let id = r.u16()?;
    let _flags = r.u16()?;
    let qd = r.u16()?;
    let counts = [r.u16()?, r.u16()?, r.u16()?];
    for _ in 0..qd {
        r.name()?;
        r.u16()?;
        r.u16()?;
    }
    let mut records = Vec::new();
    for _ in 0..counts.iter().map(|&c| c as usize).sum::<usize>() {
        let name = r.name()?;
        let kind = r.u16()?;
        let _class = r.u16()?;
        let _ttl = r.u32()?;
        let len = r.u16()? as usize;
        let start = r.pos;
        let body = buf.get(start..start + len)?;
        let data = match kind {
            TYPE_A if len == 4 => Data::A(Ipv4Addr::new(body[0], body[1], body[2], body[3])),
            TYPE_AAAA if len == 16 => {
                let b: [u8; 16] = body.try_into().ok()?;
                Data::Aaaa(Ipv6Addr::from(b))
            }
            TYPE_PTR => Data::Ptr(name_at(buf, start)?.0),
            TYPE_SRV if len >= 7 => Data::Srv {
                port: u16::from_be_bytes([body[4], body[5]]),
                target: name_at(buf, start + 6)?.0,
            },
            TYPE_TXT => {
                let mut items = Vec::new();
                let mut i = 0;
                while i < body.len() {
                    let n = body[i] as usize;
                    if let Some(s) = body.get(i + 1..i + 1 + n) {
                        items.push(String::from_utf8_lossy(s).into_owned());
                    }
                    i += 1 + n;
                }
                Data::Txt(items)
            }
            _ => Data::Other,
        };
        r.pos = start + len;
        records.push(Record { name, data });
    }
    Some(Reply { id, records })
}

/// The value of `key` in TXT strings (`model=AppleTV5,3`), case-blind.
pub fn txt_value<'a>(items: &'a [String], key: &str) -> Option<&'a str> {
    items.iter().find_map(|s| {
        let (k, v) = s.split_once('=')?;
        (k.eq_ignore_ascii_case(key) && !v.trim().is_empty()).then(|| v.trim())
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A reply packet built by hand: (name, type, rdata) records.
    pub fn reply(id: u16, records: &[(&str, u16, Vec<u8>)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&0x8400u16.to_be_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&(records.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        for (name, kind, data) in records {
            push_name(&mut out, name);
            out.extend_from_slice(&kind.to_be_bytes());
            out.extend_from_slice(&1u16.to_be_bytes());
            out.extend_from_slice(&120u32.to_be_bytes());
            out.extend_from_slice(&(data.len() as u16).to_be_bytes());
            out.extend_from_slice(data);
        }
        out
    }

    pub fn name_bytes(name: &str) -> Vec<u8> {
        let mut v = Vec::new();
        push_name(&mut v, name);
        v
    }

    pub fn txt_bytes(items: &[&str]) -> Vec<u8> {
        let mut v = Vec::new();
        for s in items {
            v.push(s.len() as u8);
            v.extend_from_slice(s.as_bytes());
        }
        v
    }

    #[test]
    fn reverse_names_round_trip() {
        let ip = Ipv4Addr::new(10, 0, 1, 23);
        assert_eq!(reverse_name(ip), "23.1.0.10.in-addr.arpa");
        assert_eq!(ip_of_reverse("23.1.0.10.in-addr.arpa."), Some(ip));
        assert_eq!(ip_of_reverse("router.local"), None);
    }

    #[test]
    fn a_query_has_its_questions() {
        let q = query(7, &[("23.1.0.10.in-addr.arpa", TYPE_PTR)]);
        assert_eq!(&q[..6], &[0, 7, 1, 0, 0, 1]);
        assert_eq!(q[12], 2, "first label is \"23\"");
        assert_eq!(&q[q.len() - 4..], &[0, 12, 0, 1]);
    }

    #[test]
    fn replies_parse_with_every_record_type() {
        let mut srv = vec![0, 0, 0, 0, 0x1f, 0x90];
        srv.extend(name_bytes("tv.local"));
        let pkt = reply(
            9,
            &[
                (
                    "23.1.0.10.in-addr.arpa",
                    TYPE_PTR,
                    name_bytes("Living-Room.local"),
                ),
                ("tv.local", TYPE_A, vec![10, 0, 1, 23]),
                (
                    "tv._airplay._tcp.local",
                    TYPE_TXT,
                    txt_bytes(&["model=AppleTV5,3", "x"]),
                ),
                ("tv._airplay._tcp.local", TYPE_SRV, srv),
                ("tv.local", 47, vec![1, 2, 3]),
            ],
        );
        let r = parse(&pkt).unwrap();
        assert_eq!(r.id, 9);
        assert_eq!(r.records[0].data, Data::Ptr("Living-Room.local".into()));
        assert_eq!(r.records[1].data, Data::A(Ipv4Addr::new(10, 0, 1, 23)));
        let Data::Txt(t) = &r.records[2].data else {
            panic!()
        };
        assert_eq!(txt_value(t, "MODEL"), Some("AppleTV5,3"));
        assert_eq!(
            r.records[3].data,
            Data::Srv {
                port: 8080,
                target: "tv.local".into()
            }
        );
        assert_eq!(r.records[4].data, Data::Other);
    }

    #[test]
    fn compressed_names_and_bad_packets() {
        // A PTR whose target points back at the question name (offset 12).
        let mut pkt = vec![0, 1, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0];
        pkt.extend(name_bytes("a.local"));
        pkt.extend_from_slice(&[0, 12, 0, 1]);
        pkt.extend_from_slice(&[0xC0, 12, 0, 12, 0, 1, 0, 0, 0, 10, 0, 2, 0xC0, 12]);
        let r = parse(&pkt).unwrap();
        assert_eq!(r.records[0].name, "a.local");
        assert_eq!(r.records[0].data, Data::Ptr("a.local".into()));
        assert_eq!(parse(&pkt[..20]), None, "cut short");
        assert_eq!(
            parse(&[0xC0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0xC0, 12]),
            None
        );
    }
}
