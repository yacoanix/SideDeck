//! Frame statistics from present events. Pure: timestamps are ticks of the trace clock.
//!
//! Each process has one stream per API and swap chain (or window). Only one stream is reported
//! per process, never a sum, so a frame seen by two providers is counted once.

use sidedeck_sensors_ipc::{FpsList, MAX_FPS, ProcessFps};
use std::collections::{HashMap, HashSet, VecDeque};

/// Window of the average and of the 1% low.
const WINDOW_SECS: i64 = 30;
/// Frames kept per stream; at more than 273 FPS the window becomes shorter than 30 s.
const MAX_SAMPLES: usize = 8192;
const MAX_PROCESSES: usize = 64;
const MAX_STREAMS: usize = 4;
const MAX_PENDING: usize = 256;
/// Fewer frames than this and "the slowest 1%" means nothing.
const MIN_LOW_SAMPLES: usize = 100;

/// Who reported a present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Api {
    Dxgi,
    D3d9,
    /// `Microsoft-Windows-DxgKrnl`: every API ends here, so it is only the fallback.
    Kernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Present {
        api: Api,
        pid: u32,
        tid: u32,
        /// Swap chain or window.
        stream: u64,
        /// The call may give up without showing a frame; wait for its result.
        may_fail: bool,
        ticks: i64,
    },
    PresentEnd {
        api: Api,
        tid: u32,
        failed: bool,
    },
    ProcessExit {
        pid: u32,
    },
}

struct Stream {
    api: Api,
    id: u64,
    last: i64,
    /// `(end of the frame, its duration)`, both in ticks.
    frames: VecDeque<(i64, i64)>,
}

/// What a stream shows at report time: its recent frame count and FPS.
struct Recent {
    index: usize,
    api: Api,
    frames: usize,
    fps: f64,
}

pub struct Tracker {
    ticks_per_second: i64,
    processes: HashMap<u32, Vec<Stream>>,
    /// Presents waiting for their result, by thread.
    pending: HashMap<u32, (Api, u32, u64, i64)>,
    ignored: HashSet<u32>,
    lost: u64,
}

impl Tracker {
    pub fn new(ticks_per_second: i64) -> Self {
        Self {
            ticks_per_second: ticks_per_second.max(1),
            processes: HashMap::new(),
            pending: HashMap::new(),
            ignored: HashSet::new(),
            lost: 0,
        }
    }

    /// Processes that are never reported (the desktop compositor).
    pub fn ignore(&mut self, pids: impl IntoIterator<Item = u32>) {
        self.ignored = pids.into_iter().collect();
        self.processes.retain(|pid, _| !self.ignored.contains(pid));
    }

    /// `total` only grows. A lost present would look like a very long frame, so on any loss
    /// the history is dropped.
    pub fn lost(&mut self, total: u64) {
        if total > self.lost {
            self.lost = total;
            self.processes.clear();
            self.pending.clear();
        }
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Present {
                api,
                pid,
                tid,
                stream,
                may_fail,
                ticks,
            } => {
                if may_fail {
                    if self.pending.len() >= MAX_PENDING {
                        self.pending.clear();
                    }
                    self.pending.insert(tid, (api, pid, stream, ticks));
                } else {
                    self.present(api, pid, stream, ticks);
                }
            }
            Event::PresentEnd { api, tid, failed } => {
                if let Some(&(started_by, pid, stream, ticks)) = self.pending.get(&tid)
                    && started_by == api
                {
                    self.pending.remove(&tid);
                    if !failed {
                        self.present(api, pid, stream, ticks);
                    }
                }
            }
            Event::ProcessExit { pid } => {
                self.processes.remove(&pid);
                self.pending.retain(|_, p| p.1 != pid);
            }
        }
    }

    fn present(&mut self, api: Api, pid: u32, id: u64, ticks: i64) {
        if pid == 0 || pid == u32::MAX || self.ignored.contains(&pid) {
            return;
        }
        let second = self.ticks_per_second;
        if !self.processes.contains_key(&pid) && self.processes.len() >= MAX_PROCESSES {
            // Only a silent process gives up its place: taking it from an active one would
            // make them push each other out and none would be measured.
            let silent = self
                .processes
                .iter()
                .map(|(&pid, s)| (s.iter().map(|s| s.last).max().unwrap_or(i64::MIN), pid))
                .min()
                .filter(|&(last, _)| ticks.saturating_sub(last) > second);
            let Some((_, silent)) = silent else {
                return;
            };
            self.processes.remove(&silent);
        }
        let streams = self.processes.entry(pid).or_default();
        let Some(stream) = streams.iter_mut().find(|s| s.api == api && s.id == id) else {
            if streams.len() >= MAX_STREAMS
                && let Some((oldest, _)) = streams.iter().enumerate().min_by_key(|(_, s)| s.last)
            {
                streams.swap_remove(oldest);
            }
            streams.push(Stream {
                api,
                id,
                last: ticks,
                frames: VecDeque::new(),
            });
            return;
        };
        let duration = ticks.saturating_sub(stream.last);
        if duration <= 0 {
            // Out of order or the same instant. A large step back restarts the stream.
            if duration < -2 * second {
                stream.frames.clear();
                stream.last = ticks;
            }
            return;
        }
        stream.last = ticks;
        // A longer pause is a loading screen or a minimized window, not a frame.
        if duration <= 2 * second {
            stream.frames.push_back((ticks, duration));
        }
        while stream.frames.len() > MAX_SAMPLES
            || stream
                .frames
                .front()
                .is_some_and(|f| f.0 < ticks - WINDOW_SECS * second)
        {
            stream.frames.pop_front();
        }
    }

    /// The most active processes, at most as many as a frame carries.
    pub fn report(&mut self, now: i64) -> FpsList {
        let second = self.ticks_per_second;
        // Events arrive up to a second late (the flush period), so "live" is generous.
        let live = second * 5 / 2;
        self.processes.retain(|_, streams| {
            streams.retain(|s| now.saturating_sub(s.last) <= WINDOW_SECS * second);
            !streams.is_empty()
        });

        let mut chosen: Vec<(f64, u32, usize)> = Vec::new();
        for (&pid, streams) in &self.processes {
            let recent: Vec<Recent> = streams
                .iter()
                .enumerate()
                .filter(|(_, s)| now.saturating_sub(s.last) <= live)
                .filter_map(|(index, s)| {
                    // The last second of this stream, whenever it was delivered.
                    let (mut frames, mut ticks) = (0usize, 0i64);
                    for &(end, duration) in s.frames.iter().rev() {
                        if end <= s.last - second {
                            break;
                        }
                        frames += 1;
                        ticks = ticks.saturating_add(duration);
                    }
                    (frames > 0).then_some(Recent {
                        index,
                        api: s.api,
                        frames,
                        fps: frames as f64 * second as f64 / ticks as f64,
                    })
                })
                .collect();
            let busiest = |kernel: bool| {
                recent
                    .iter()
                    .filter(|r| (r.api == Api::Kernel) == kernel)
                    .max_by_key(|r| r.frames)
            };
            // The runtime's own events win. The kernel's are used when there are none, or
            // when they show far more frames (a Vulkan game with a small DXGI overlay).
            let best = match (busiest(false), busiest(true)) {
                (Some(runtime), Some(kernel)) if kernel.frames > 2 * runtime.frames + 5 => kernel,
                (Some(runtime), _) => runtime,
                (None, Some(kernel)) => kernel,
                (None, None) => continue,
            };
            chosen.push((best.fps, pid, best.index));
        }
        chosen.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

        let mut list = FpsList::default();
        for (fps, pid, index) in chosen.into_iter().take(sidedeck_sensors_ipc::MAX_PROCESSES) {
            let stream = &self.processes[&pid][index];
            let (avg, low1) = self.statistics(stream);
            list.push(ProcessFps {
                pid,
                fps: (fps as f32).min(MAX_FPS),
                avg,
                low1,
            });
        }
        list
    }

    /// Average FPS (frames divided by their total time) and 1% low over the window.
    ///
    /// The 1% low is the frame rate of the single frame time at the boundary of the slowest 1%
    /// of frames, as in RivaTuner's default (linear) percentile mode.
    fn statistics(&self, stream: &Stream) -> (Option<f32>, Option<f32>) {
        let second = self.ticks_per_second as f64;
        let mut durations: Vec<i64> = stream.frames.iter().map(|f| f.1).collect();
        let total: i64 = durations.iter().sum();
        if total <= 0 {
            return (None, None);
        }
        let avg = (durations.len() as f64 * second / total as f64) as f32;
        let low1 = (durations.len() >= MIN_LOW_SAMPLES).then(|| {
            let slowest = durations.len() / 100;
            let (_, boundary, _) = durations.select_nth_unstable_by(slowest - 1, |a, b| b.cmp(a));
            (second / *boundary as f64) as f32
        });
        (Some(avg), low1)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Ticks per second of the synthetic clock: microseconds.
    pub const SECOND: i64 = 1_000_000;

    pub fn present(api: Api, pid: u32, stream: u64, ticks: i64) -> Event {
        Event::Present {
            api,
            pid,
            tid: pid + 1,
            stream,
            may_fail: false,
            ticks,
        }
    }

    /// Presents every `step` ticks from `from` to `to`.
    fn run(tracker: &mut Tracker, api: Api, pid: u32, from: i64, to: i64, step: i64) {
        let mut t = from;
        while t <= to {
            tracker.handle(present(api, pid, 7, t));
            t += step;
        }
    }

    fn only(list: FpsList) -> ProcessFps {
        assert_eq!(list.as_slice().len(), 1, "{:?}", list.as_slice());
        list.as_slice()[0]
    }

    fn close(value: Option<f32>, expected: f32) -> bool {
        value.is_some_and(|v| (v - expected).abs() < 0.5)
    }

    #[test]
    fn steady_rates() {
        for rate in [60, 144] {
            let mut tracker = Tracker::new(SECOND);
            run(&mut tracker, Api::Dxgi, 10, 0, 10 * SECOND, SECOND / rate);
            let p = only(tracker.report(10 * SECOND));
            let rate = rate as f32;
            assert!(close(Some(p.fps), rate), "{}", p.fps);
            assert!(close(p.avg, rate) && close(p.low1, rate), "{p:?}");
        }
    }

    #[test]
    fn stutter_shows_in_the_1_percent_low_but_hardly_in_the_average() {
        let mut tracker = Tracker::new(SECOND);
        let mut t = 0;
        // 2% of the frames take 50 ms, the rest 10 ms.
        for i in 0..1000 {
            t += if i % 50 == 0 { 50_000 } else { 10_000 };
            tracker.handle(present(Api::Dxgi, 10, 7, t));
        }
        let p = only(tracker.report(t));
        assert!(close(p.low1, 20.0), "{p:?}");
        assert!(p.avg.unwrap() > 90.0, "{p:?}");
        // With only 0.5% slow frames the boundary of the slowest 1% is a normal one.
        let mut tracker = Tracker::new(SECOND);
        let mut t = 0;
        for i in 0..1000 {
            t += if i % 200 == 1 { 50_000 } else { 10_000 };
            tracker.handle(present(Api::Dxgi, 10, 7, t));
        }
        assert!(close(only(tracker.report(t)).low1, 100.0));
    }

    #[test]
    fn few_frames_give_no_1_percent_low() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Dxgi, 10, 0, SECOND, 20_000);
        let p = only(tracker.report(SECOND));
        assert_eq!(p.low1, None);
        assert!(close(p.avg, 50.0));
    }

    #[test]
    fn a_frame_seen_by_two_providers_counts_once() {
        let mut tracker = Tracker::new(SECOND);
        for i in 0..300 {
            let t = i * 10_000;
            tracker.handle(present(Api::Dxgi, 10, 7, t));
            tracker.handle(present(Api::Kernel, 10, 99, t + 50));
            tracker.handle(present(Api::D3d9, 10, 3, t + 20));
        }
        assert!(close(Some(only(tracker.report(3 * SECOND)).fps), 100.0));
    }

    #[test]
    fn kernel_events_cover_apis_without_their_own() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Kernel, 10, 0, 3 * SECOND, 10_000);
        assert!(close(Some(only(tracker.report(3 * SECOND)).fps), 100.0));
        // A 5 FPS DXGI overlay inside that process does not take over.
        run(&mut tracker, Api::Dxgi, 10, 0, 6 * SECOND, 200_000);
        run(
            &mut tracker,
            Api::Kernel,
            10,
            3 * SECOND,
            6 * SECOND,
            10_000,
        );
        assert!(close(Some(only(tracker.report(6 * SECOND)).fps), 100.0));
    }

    #[test]
    fn several_processes_are_ranked_and_bounded() {
        let mut tracker = Tracker::new(SECOND);
        let mut events: Vec<(i64, u32)> = Vec::new();
        for pid in 1..=100u32 {
            let step = 20_000 - i64::from(pid) * 50;
            events.extend((0..=2 * SECOND / step).map(|i| (i * step, pid)));
        }
        // In time order, as a session delivers them.
        events.sort_unstable();
        for (ticks, pid) in events {
            tracker.handle(present(Api::Dxgi, pid, 7, ticks));
        }
        let list = tracker.report(2 * SECOND);
        let pids: Vec<u32> = list.as_slice().iter().map(|p| p.pid).collect();
        // The first 64 keep their places; the busiest 8 of them are reported.
        assert_eq!(pids, [64, 63, 62, 61, 60, 59, 58, 57]);
        assert_eq!(tracker.processes.len(), MAX_PROCESSES);
        // Once they fall silent, a newcomer gets in.
        run(&mut tracker, Api::Dxgi, 500, 4 * SECOND, 5 * SECOND, 10_000);
        assert_eq!(tracker.report(5 * SECOND).as_slice()[0].pid, 500);
        assert_eq!(tracker.processes.len(), MAX_PROCESSES);
    }

    #[test]
    fn memory_per_process_is_bounded() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Dxgi, 10, 0, 20 * SECOND, 1_000);
        for stream in 0..100 {
            tracker.handle(present(
                Api::Dxgi,
                10,
                stream + 100,
                21 * SECOND + stream as i64,
            ));
        }
        let streams = &tracker.processes[&10];
        assert_eq!(streams.len(), MAX_STREAMS);
        assert!(streams.iter().all(|s| s.frames.len() <= MAX_SAMPLES));
    }

    #[test]
    fn silent_processes_vanish_and_old_frames_leave_the_window() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Dxgi, 10, 0, 5 * SECOND, 50_000);
        assert_eq!(tracker.report(7 * SECOND).as_slice().len(), 1);
        assert!(tracker.report(8 * SECOND).as_slice().is_empty());
        // 40 s at 100 FPS after that: the slow past is gone from the average.
        run(
            &mut tracker,
            Api::Dxgi,
            10,
            10 * SECOND,
            50 * SECOND,
            10_000,
        );
        assert!(close(only(tracker.report(50 * SECOND)).avg, 100.0));
        tracker.report(100 * SECOND);
        assert!(tracker.processes.is_empty());
    }

    #[test]
    fn exit_and_pid_reuse_start_from_nothing() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Dxgi, 10, 0, 5 * SECOND, 10_000);
        tracker.handle(Event::ProcessExit { pid: 10 });
        assert!(tracker.report(5 * SECOND).as_slice().is_empty());
        run(
            &mut tracker,
            Api::Dxgi,
            10,
            5 * SECOND + 1,
            7 * SECOND,
            50_000,
        );
        assert!(close(only(tracker.report(7 * SECOND)).avg, 20.0));
    }

    #[test]
    fn clock_jumps_and_long_pauses_are_not_frames() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Dxgi, 10, 0, 3 * SECOND, 10_000);
        // A 20 s pause, then a step back of 10 s.
        run(
            &mut tracker,
            Api::Dxgi,
            10,
            23 * SECOND,
            25 * SECOND,
            10_000,
        );
        let p = only(tracker.report(25 * SECOND));
        assert!(close(p.avg, 100.0) && close(p.low1, 100.0), "{p:?}");
        run(
            &mut tracker,
            Api::Dxgi,
            10,
            15 * SECOND,
            17 * SECOND,
            20_000,
        );
        assert!(close(only(tracker.report(17 * SECOND)).fps.into(), 50.0));
        // One event out of order is skipped.
        tracker.handle(present(Api::Dxgi, 10, 7, 17 * SECOND - 5));
        assert!(close(only(tracker.report(17 * SECOND)).avg, 50.0));
    }

    #[test]
    fn lost_events_drop_the_history() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Dxgi, 10, 0, 3 * SECOND, 10_000);
        tracker.lost(0);
        assert_eq!(tracker.report(3 * SECOND).as_slice().len(), 1);
        tracker.lost(4);
        assert!(tracker.report(3 * SECOND).as_slice().is_empty());
        run(&mut tracker, Api::Dxgi, 10, 4 * SECOND, 6 * SECOND, 10_000);
        tracker.lost(4);
        assert_eq!(tracker.report(6 * SECOND).as_slice().len(), 1);
    }

    #[test]
    fn a_present_that_gave_up_is_not_a_frame() {
        let mut tracker = Tracker::new(SECOND);
        // A busy loop: nine refused attempts for each frame that is shown.
        for i in 0..1000i64 {
            tracker.handle(Event::Present {
                api: Api::Dxgi,
                pid: 10,
                tid: 1,
                stream: 7,
                may_fail: true,
                ticks: i * 1_000,
            });
            tracker.handle(Event::PresentEnd {
                api: Api::Dxgi,
                tid: 1,
                failed: i % 10 != 0,
            });
        }
        assert!(close(Some(only(tracker.report(SECOND)).fps), 100.0));
    }

    #[test]
    fn the_compositor_is_never_reported() {
        let mut tracker = Tracker::new(SECOND);
        run(&mut tracker, Api::Dxgi, 10, 0, SECOND, 10_000);
        tracker.ignore([10]);
        run(&mut tracker, Api::Dxgi, 10, SECOND, 2 * SECOND, 10_000);
        assert!(tracker.report(2 * SECOND).as_slice().is_empty());
    }
}
