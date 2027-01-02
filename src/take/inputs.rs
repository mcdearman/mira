//! The run's inputs by tick: what scripted events and recorded play write, and what the systems
//! of a tick read. See `docs/TAKE_CHECKPOINTS.md`.

/// One input: at a tick, of a kind the game names, with whatever bytes it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// The tick it is read at: stepping from this tick sees it.
    pub tick: u64,
    /// What it is, in the game's own words: `"push"`, `"release"`, `"player.jump"`.
    pub kind: String,
    pub data: Vec<u8>,
}

/// A run's inputs, in tick order: a resource. A game records into it (a script its events
/// ahead of time, a player's play as it comes in), and its systems in the fixed stages read the
/// inputs of the tick being stepped ([`InputLog::at`] with `SimClock::tick()`), never the
/// frame's. So a run stepped again from a checkpoint, with the same log, sees the same inputs at
/// the same ticks.
///
/// ```
/// use mira::take::InputLog;
/// let mut log = InputLog::default();
/// log.record(700, "push", 2.5f32.to_le_bytes());
/// assert_eq!(log.kind_at(700, "push").count(), 1);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputLog {
    entries: Vec<Input>,
}

impl InputLog {
    /// Records an input at `tick`, after any already at that tick.
    pub fn record(&mut self, tick: u64, kind: impl Into<String>, data: impl Into<Vec<u8>>) {
        let at = self.entries.partition_point(|e| e.tick <= tick);
        self.entries.insert(at, Input { tick, kind: kind.into(), data: data.into() });
    }

    /// The inputs of `tick`, in the order they were recorded.
    pub fn at(&self, tick: u64) -> &[Input] {
        let start = self.entries.partition_point(|e| e.tick < tick);
        let end = self.entries.partition_point(|e| e.tick <= tick);
        &self.entries[start..end]
    }

    /// The data of each input of `kind` at `tick`.
    pub fn kind_at<'a>(&'a self, tick: u64, kind: &'a str) -> impl Iterator<Item = &'a [u8]> + 'a {
        self.at(tick).iter().filter(move |e| e.kind == kind).map(|e| e.data.as_slice())
    }

    /// Every input, in tick order.
    pub fn entries(&self) -> &[Input] {
        &self.entries
    }

    /// The inputs from `tick` on: those still to be read by a run at `tick`.
    pub fn from_tick(&self, tick: u64) -> Self {
        Self { entries: self.entries[self.entries.partition_point(|e| e.tick < tick)..].to_vec() }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Every input as bytes, the same on every platform: for a take's fingerprint
    /// (`Baker::fingerprint_of`).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for e in &self.entries {
            out.extend_from_slice(&e.tick.to_le_bytes());
            out.extend_from_slice(&(e.kind.len() as u32).to_le_bytes());
            out.extend_from_slice(e.kind.as_bytes());
            out.extend_from_slice(&(e.data.len() as u32).to_le_bytes());
            out.extend_from_slice(&e.data);
        }
        out
    }

    pub(crate) fn from_entries(entries: Vec<Input>) -> Self {
        let mut log = Self { entries };
        log.entries.sort_by_key(|e| e.tick);
        log
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_kept_in_tick_order_and_read_by_tick() {
        let mut log = InputLog::default();
        log.record(9, "b", [2]);
        log.record(3, "a", [1]);
        log.record(9, "a", [3]);
        assert_eq!(log.entries().iter().map(|e| e.tick).collect::<Vec<_>>(), vec![3, 9, 9]);
        // Same tick: in the order recorded.
        assert_eq!(log.at(9).iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), vec!["b", "a"]);
        assert!(log.at(4).is_empty());
        assert_eq!(log.kind_at(9, "a").collect::<Vec<_>>(), vec![&[3u8][..]]);
        assert_eq!(log.from_tick(4).len(), 2);
        assert_eq!(log.from_tick(10).len(), 0);
    }
}
