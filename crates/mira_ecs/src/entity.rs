use std::fmt;

/// A handle to an entity. The generation detects stale handles after an index is recycled.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Entity {
    index: u32,
    generation: u32,
}

impl Entity {
    pub fn index(self) -> u32 {
        self.index
    }

    pub fn generation(self) -> u32 {
        self.generation
    }

    /// Packs the handle into one integer, for passing across an FFI boundary.
    pub fn to_bits(self) -> u64 {
        (self.generation as u64) << 32 | self.index as u64
    }

    pub fn from_bits(bits: u64) -> Self {
        Self {
            index: bits as u32,
            generation: (bits >> 32) as u32,
        }
    }
}

impl fmt::Debug for Entity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}v{}", self.index, self.generation)
    }
}

/// Allocates entity ids and tracks which are alive.
#[derive(Default)]
pub struct Entities {
    generations: Vec<u32>,
    alive: Vec<bool>,
    free: Vec<u32>,
    len: usize,
}

impl Entities {
    pub fn alloc(&mut self) -> Entity {
        self.len += 1;
        if let Some(index) = self.free.pop() {
            let i = index as usize;
            self.alive[i] = true;
            Entity {
                index,
                generation: self.generations[i],
            }
        } else {
            let index = u32::try_from(self.generations.len()).expect("entity index overflow");
            self.generations.push(0);
            self.alive.push(true);
            Entity {
                index,
                generation: 0,
            }
        }
    }

    pub fn free(&mut self, entity: Entity) -> bool {
        if !self.contains(entity) {
            return false;
        }
        let i = entity.index as usize;
        self.alive[i] = false;
        // Bump the generation so any handle still pointing at this slot goes stale. A slot
        // whose generations have all been used is retired rather than started again at 0,
        // where an old handle would come to life again.
        if let Some(next) = self.generations[i].checked_add(1) {
            self.generations[i] = next;
            self.free.push(entity.index);
        }
        self.len -= 1;
        true
    }

    pub fn contains(&self, entity: Entity) -> bool {
        let i = entity.index as usize;
        i < self.alive.len() && self.alive[i] && self.generations[i] == entity.generation
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn iter(&self) -> impl Iterator<Item = Entity> + '_ {
        self.alive
            .iter()
            .enumerate()
            .filter(|(_, alive)| **alive)
            .map(|(i, _)| Entity {
                index: i as u32,
                generation: self.generations[i],
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_whose_generations_are_used_up_is_retired() {
        let mut entities = Entities::default();
        let first = entities.alloc();
        entities.generations[first.index as usize] = u32::MAX;
        let last = Entity {
            index: first.index,
            generation: u32::MAX,
        };
        assert!(entities.free(last));
        // Never handed out again, so no handle from any generation of it comes back to life.
        let next = entities.alloc();
        assert_ne!(next.index, first.index);
        assert!(!entities.contains(last));
        assert!(!entities.contains(Entity {
            index: first.index,
            generation: 0
        }));
    }
}
