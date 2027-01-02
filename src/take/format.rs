//! The take file, byte by byte. Little-endian throughout.
//!
//! ```text
//! "MIRATAKE"                      8 bytes
//! format version                  u32
//! header length                   u32, then the header:
//!   units, solver version         strings (u32 length, UTF-8)
//!   fingerprint                   u64
//!   hz, sample_every, chunk_ticks u32 each
//!   first_tick, last_tick         u64 each
//!   complete                      u8
//! track count                     u32, then each track:
//!   name                          u8 (0 none, 1 some) then a string
//!   born                          u64
//!   gone                          u8 then u64
//!   color, inside                 3 f32 each
//!   stuff                         u8 then a string
//!   shape count                   u32, then each: offset 3 f32, turn 4 f32, kind u8 and its numbers
//! chunk count                     u32, then each chunk:
//!   start, end                    u64 each
//!   byte length                   u64: the rest of the chunk, so a reader can step over it
//!   frame count                   u32, then each: tick u64, pose count u32, then each pose:
//!     key u32, translation 3 f32, rotation 4 f32, scale 3 f32,
//!     linear velocity 3 f32, angular velocity 3 f32, flags u8 (1 = teleport)
//! ```
//!
//! An incomplete take is written the same way, with `complete` 0; a file cut off partway through
//! a chunk is read up to the last whole chunk, and reads as incomplete whatever its header says.
//! Its `last_tick` is read as the last tick it holds a sample of.

use std::io::{self, Read, Write};

use glam::{Quat, Vec3};

use super::{Chunk, Frame, Pose, Take, TakeHeader, Track, TrackLook, TrackShape, FORMAT_VERSION};

const MAGIC: &[u8; 8] = b"MIRATAKE";

/// Why a take could not be read or written.
#[derive(Debug)]
pub enum TakeError {
    Io(io::Error),
    /// Not a take file.
    NotATake,
    /// A take of another format version than [`FORMAT_VERSION`].
    Version(u32),
    /// The numbers don't add up.
    Corrupt(&'static str),
}

impl std::fmt::Display for TakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TakeError::Io(e) => write!(f, "take file: {e}"),
            TakeError::NotATake => write!(f, "not a take file"),
            TakeError::Version(v) => write!(f, "take format version {v}, this build reads {FORMAT_VERSION}"),
            TakeError::Corrupt(what) => write!(f, "take file corrupt: {what}"),
        }
    }
}

impl std::error::Error for TakeError {}

impl From<io::Error> for TakeError {
    fn from(e: io::Error) -> Self {
        TakeError::Io(e)
    }
}

/// The most of anything a reader takes from a count before it believes it, so a corrupt count
/// can't ask for a huge allocation.
const MOST: u32 = 1 << 24;

pub(super) fn write(take: &Take, out: &mut impl Write) -> Result<(), TakeError> {
    out.write_all(MAGIC)?;
    u32_(out, FORMAT_VERSION)?;
    let mut header = Vec::new();
    write_header(&take.header, &mut header)?;
    u32_(out, header.len() as u32)?;
    out.write_all(&header)?;
    u32_(out, take.tracks.len() as u32)?;
    for track in &take.tracks {
        write_track(track, out)?;
    }
    u32_(out, take.chunks.len() as u32)?;
    for chunk in &take.chunks {
        write_chunk(chunk, out)?;
    }
    Ok(())
}

/// One chunk, as it goes in the file: for a baker that writes chunks as they fill.
pub(super) fn write_chunk(chunk: &Chunk, out: &mut impl Write) -> Result<(), TakeError> {
    u64_(out, chunk.start)?;
    u64_(out, chunk.end)?;
    let mut body = Vec::new();
    u32_(&mut body, chunk.frames.len() as u32)?;
    for frame in &chunk.frames {
        u64_(&mut body, frame.tick)?;
        u32_(&mut body, frame.poses.len() as u32)?;
        for (key, pose) in &frame.poses {
            u32_(&mut body, *key)?;
            vec3(&mut body, pose.translation)?;
            quat(&mut body, pose.rotation)?;
            vec3(&mut body, pose.scale)?;
            vec3(&mut body, pose.linear_velocity)?;
            vec3(&mut body, pose.angular_velocity)?;
            body.write_all(&[u8::from(pose.teleport)])?;
        }
    }
    u64_(out, body.len() as u64)?;
    out.write_all(&body)?;
    Ok(())
}

fn write_header(h: &TakeHeader, out: &mut impl Write) -> Result<(), TakeError> {
    string(out, &h.units)?;
    string(out, &h.solver_version)?;
    u64_(out, h.fingerprint)?;
    u32_(out, h.hz)?;
    u32_(out, h.sample_every)?;
    u32_(out, h.chunk_ticks)?;
    u64_(out, h.first_tick)?;
    u64_(out, h.last_tick)?;
    out.write_all(&[u8::from(h.complete)])?;
    Ok(())
}

fn write_track(t: &Track, out: &mut impl Write) -> Result<(), TakeError> {
    match &t.name {
        Some(name) => {
            out.write_all(&[1])?;
            string(out, name)?;
        }
        None => out.write_all(&[0])?,
    }
    u64_(out, t.born)?;
    match t.gone {
        Some(g) => {
            out.write_all(&[1])?;
            u64_(out, g)?;
        }
        None => out.write_all(&[0])?,
    }
    f32s(out, &t.look.color)?;
    f32s(out, &t.look.inside)?;
    match &t.look.stuff {
        Some(stuff) => {
            out.write_all(&[1])?;
            string(out, stuff)?;
        }
        None => out.write_all(&[0])?,
    }
    u32_(out, t.look.shapes.len() as u32)?;
    for (offset, turn, shape) in &t.look.shapes {
        vec3(out, *offset)?;
        quat(out, *turn)?;
        match shape {
            TrackShape::Sphere { radius } => {
                out.write_all(&[0])?;
                f32s(out, &[*radius])?;
            }
            TrackShape::Cuboid { half } => {
                out.write_all(&[1])?;
                vec3(out, *half)?;
            }
            TrackShape::Capsule { half_height, radius } => {
                out.write_all(&[2])?;
                f32s(out, &[*half_height, *radius])?;
            }
            TrackShape::Convex { faces, cut } => {
                out.write_all(&[3])?;
                u32_(out, faces.len() as u32)?;
                for (i, face) in faces.iter().enumerate() {
                    out.write_all(&[u8::from(cut.get(i).copied().unwrap_or(false))])?;
                    u32_(out, face.len() as u32)?;
                    for p in face {
                        vec3(out, *p)?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn read(input: &mut impl Read) -> Result<Take, TakeError> {
    let mut magic = [0; 8];
    input.read_exact(&mut magic).map_err(|_| TakeError::NotATake)?;
    if &magic != MAGIC {
        return Err(TakeError::NotATake);
    }
    let version = r_u32(input)?;
    if version != FORMAT_VERSION {
        return Err(TakeError::Version(version));
    }
    let header_len = r_u32(input)?;
    let mut header_bytes = vec![0; counted(header_len)? as usize];
    input.read_exact(&mut header_bytes)?;
    let header = read_header(&mut header_bytes.as_slice())?;
    let tracks = (0..counted(r_u32(input)?)?).map(|key| read_track(key, input)).collect::<Result<Vec<_>, _>>()?;
    let count = counted(r_u32(input)?)?;
    let mut chunks = Vec::new();
    // A file that ends before its last chunk does (a bake cut short, a copy that stopped)
    // keeps the chunks it has whole, and reads as incomplete whatever its header says.
    let mut cut_short = false;
    for _ in 0..count {
        match read_chunk(input, tracks.len() as u32)? {
            Some(chunk) => chunks.push(chunk),
            None => {
                cut_short = true;
                break;
            }
        }
    }
    let mut take = Take { header, tracks, chunks };
    if cut_short {
        take.header.complete = false;
    }
    if !take.header.complete {
        // What the file holds, not what the header hoped.
        match take.chunks.last().and_then(|c| c.frames.last()) {
            Some(last) => take.header.last_tick = take.header.last_tick.min(last.tick),
            None => take.header.last_tick = take.header.first_tick,
        }
    }
    Ok(take)
}

fn read_header(input: &mut impl Read) -> Result<TakeHeader, TakeError> {
    Ok(TakeHeader {
        format_version: FORMAT_VERSION,
        units: r_string(input)?,
        solver_version: r_string(input)?,
        fingerprint: r_u64(input)?,
        hz: r_u32(input)?,
        sample_every: r_u32(input)?.max(1),
        chunk_ticks: r_u32(input)?.max(1),
        first_tick: r_u64(input)?,
        last_tick: r_u64(input)?,
        complete: r_u8(input)? != 0,
    })
}

fn read_track(key: u32, input: &mut impl Read) -> Result<Track, TakeError> {
    let name = if r_u8(input)? != 0 { Some(r_string(input)?) } else { None };
    let born = r_u64(input)?;
    let gone = if r_u8(input)? != 0 { Some(r_u64(input)?) } else { None };
    let color = r_f32x3(input)?;
    let inside = r_f32x3(input)?;
    let stuff = if r_u8(input)? != 0 { Some(r_string(input)?) } else { None };
    let mut shapes = Vec::new();
    for _ in 0..counted(r_u32(input)?)? {
        let offset = r_vec3(input)?;
        let turn = r_quat(input)?;
        let shape = match r_u8(input)? {
            0 => TrackShape::Sphere { radius: r_f32(input)? },
            1 => TrackShape::Cuboid { half: r_vec3(input)? },
            2 => TrackShape::Capsule { half_height: r_f32(input)?, radius: r_f32(input)? },
            3 => {
                let n = counted(r_u32(input)?)?;
                let (mut faces, mut cut) = (Vec::new(), Vec::new());
                for _ in 0..n {
                    cut.push(r_u8(input)? != 0);
                    let m = counted(r_u32(input)?)?;
                    faces.push((0..m).map(|_| r_vec3(input)).collect::<Result<Vec<_>, _>>()?);
                }
                TrackShape::Convex { faces, cut }
            }
            _ => return Err(TakeError::Corrupt("unknown shape")),
        };
        shapes.push((offset, turn, shape));
    }
    Ok(Track { key, name, look: TrackLook { shapes, color, inside, stuff }, born, gone })
}

/// One chunk, or `None` if the file ends before it does.
fn read_chunk(input: &mut impl Read, tracks: u32) -> Result<Option<Chunk>, TakeError> {
    let mut head = [0; 24];
    if !whole(input, &mut head)? {
        return Ok(None);
    }
    let word = |i: usize| u64::from_le_bytes(head[i * 8..i * 8 + 8].try_into().expect("eight bytes"));
    let (start, end, len) = (word(0), word(1), word(2));
    if len > u64::from(MOST) * 64 {
        return Err(TakeError::Corrupt("chunk too long"));
    }
    if end < start {
        return Err(TakeError::Corrupt("chunk ends before it starts"));
    }
    let mut body = vec![0; len as usize];
    if !whole(input, &mut body)? {
        return Ok(None);
    }
    // The chunk is all here: from now on, running out is a fault in it, not a file cut short.
    let short = |_: io::Error| TakeError::Corrupt("chunk shorter than it says");
    let body = &mut body.as_slice();
    let mut frames = Vec::new();
    for _ in 0..counted(r_u32(body).map_err(short)?)? {
        let tick = r_u64(body).map_err(short)?;
        if tick < start || tick >= end {
            return Err(TakeError::Corrupt("frame outside its chunk"));
        }
        let n = counted(r_u32(body).map_err(short)?)?;
        let mut poses = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let key = r_u32(body).map_err(short)?;
            if key >= tracks {
                return Err(TakeError::Corrupt("pose of no track"));
            }
            let pose = read_pose(body).map_err(short)?;
            poses.push((key, pose));
        }
        frames.push(Frame { tick, poses });
    }
    Ok(Some(Chunk { start, end, frames }))
}

fn read_pose(body: &mut impl Read) -> io::Result<Pose> {
    Ok(Pose {
        translation: r_vec3(body)?,
        rotation: r_quat(body)?,
        scale: r_vec3(body)?,
        linear_velocity: r_vec3(body)?,
        angular_velocity: r_vec3(body)?,
        teleport: r_u8(body)? & 1 != 0,
    })
}

/// Fills `buf`, or says the input ended first.
fn whole(input: &mut impl Read, buf: &mut [u8]) -> Result<bool, TakeError> {
    match input.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn counted(n: u32) -> Result<u32, TakeError> {
    if n > MOST {
        Err(TakeError::Corrupt("count too large"))
    } else {
        Ok(n)
    }
}

fn u32_(out: &mut impl Write, n: u32) -> io::Result<()> {
    out.write_all(&n.to_le_bytes())
}

fn u64_(out: &mut impl Write, n: u64) -> io::Result<()> {
    out.write_all(&n.to_le_bytes())
}

fn f32s(out: &mut impl Write, ns: &[f32]) -> io::Result<()> {
    for n in ns {
        out.write_all(&n.to_le_bytes())?;
    }
    Ok(())
}

fn vec3(out: &mut impl Write, v: Vec3) -> io::Result<()> {
    f32s(out, &v.to_array())
}

fn quat(out: &mut impl Write, q: Quat) -> io::Result<()> {
    f32s(out, &q.to_array())
}

fn string(out: &mut impl Write, s: &str) -> io::Result<()> {
    u32_(out, s.len() as u32)?;
    out.write_all(s.as_bytes())
}

fn r_u8(input: &mut impl Read) -> io::Result<u8> {
    let mut b = [0; 1];
    input.read_exact(&mut b)?;
    Ok(b[0])
}

fn r_u32(input: &mut impl Read) -> io::Result<u32> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn r_u64(input: &mut impl Read) -> io::Result<u64> {
    let mut b = [0; 8];
    input.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn r_f32(input: &mut impl Read) -> io::Result<f32> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(f32::from_le_bytes(b))
}

fn r_f32x3(input: &mut impl Read) -> io::Result<[f32; 3]> {
    Ok([r_f32(input)?, r_f32(input)?, r_f32(input)?])
}

fn r_vec3(input: &mut impl Read) -> io::Result<Vec3> {
    Ok(Vec3::from_array(r_f32x3(input)?))
}

fn r_quat(input: &mut impl Read) -> io::Result<Quat> {
    Ok(Quat::from_array([r_f32(input)?, r_f32(input)?, r_f32(input)?, r_f32(input)?]))
}

fn r_string(input: &mut impl Read) -> Result<String, TakeError> {
    let n = counted(r_u32(input)?)?;
    let mut bytes = vec![0; n as usize];
    input.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(|_| TakeError::Corrupt("name not UTF-8"))
}
