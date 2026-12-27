//! What everything here is made from is the engine's noise (docs/NOISE.md), and work shared out
//! among all the cores.

pub use mira::noise::{cells2, far3, fractal2, fractal3, gradient2, gradient3, gullies, hash3, lerp, mix, nearest2, ridged2, rolling, seen, smoothstep, unit, Dice};

/// Works something out for each number up to `count`, on every core, in order. The engine's own leaves
/// one core for the picture; here nothing is shown until the work is done.
pub fn on_every_core<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let piece = count.div_ceil(threads * 8).max(1);
    let mut done: Vec<(usize, Vec<T>)> = std::thread::scope(|scope| {
        let hands: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let at = next.fetch_add(piece, std::sync::atomic::Ordering::Relaxed);
                        if at >= count {
                            return mine;
                        }
                        mine.push((at, (at..(at + piece).min(count)).map(&work).collect()));
                    }
                })
            })
            .collect();
        hands.into_iter().flat_map(|hand| hand.join().expect("a worker thread stopped")).collect()
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().flat_map(|(_, part)| part).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn work_shared_out_comes_back_in_order() {
        assert_eq!(super::on_every_core(1000, |i| i * 2), (0..1000).map(|i| i * 2).collect::<Vec<_>>());
    }
}
