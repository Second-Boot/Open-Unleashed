//! `NFS_NET_DUMP`: a tick's row of the input-exchange race.

use super::*;

impl App {
    /// **TEST GLUE** `NFS_NET_DUMP`: the rows of the tick (see [`Self::net_dump_tick`]). Moved out of `game_tick` unchanged.
    pub(super) fn tick_net_dump(&mut self) {
        let Some(v) = self.vehicle.as_ref() else {
            return;
        };
        // (a network race played back from a file dumps the same rows, its lanes' race indices standing for
        // the session's: `NFS_NET_DUMP` proves the playback against the live race)
        if self.net_dump.is_none()
            && self.replay_net.is_some()
            && let Some(path) = nfs_game::config::cfg().nfs_net_dump.as_str()
            && let Ok(f) = std::fs::File::create(&path)
        {
            self.net_dump = Some(std::io::BufWriter::new(f));
            use std::io::Write;
            if let Ok(mut sf) = std::fs::File::create(format!("{path}.specs"))
                && let Some(rn) = self.replay_net.as_ref()
            {
                let mut cars: Vec<(u32, String)> = vec![(rn.local_index, format!("{:#?}", self.specs))];
                for (k, o) in self.road.opponents.iter().enumerate() {
                    if let Some(&i) = rn.seats.get(k).filter(|i| **i != u32::MAX) {
                        cars.push((i, format!("{:#?}", o.specs)));
                    }
                }
                cars.sort_by_key(|c| c.0);
                for (i, t) in cars {
                    let _ = writeln!(sf, "=== car {i}\n{t}");
                }
            }
        }
        let dump_index: Option<(Option<u32>, Vec<Option<u32>>)> = match (self.net.session.as_ref(), self.replay_net.as_ref()) {
            (Some(n), _) => Some((n.local_race_index(), (0..self.road.opponents.len()).map(|k| n.seat_race_index(k)).collect())),
            (None, Some(r)) => Some((Some(r.local_index), r.seats.iter().map(|&i| (i != u32::MAX).then_some(i)).collect())),
            (None, None) => None,
        };
        // (test glue: every car's whole `Vehicle` after the first tick, to diff two machines' or a replay's)
        if self.tick == 0
            && self.net_dump.is_some()
            && let Some((local, seat_index)) = dump_index.as_ref()
            && let Some(path) = nfs_game::config::cfg().nfs_net_dump.as_str()
            && let Ok(mut f) = std::fs::File::create(format!("{path}.t1"))
        {
            use std::io::Write;
            let mut cars: Vec<(u32, String)> = Vec::new();
            if let Some(i) = local {
                cars.push((*i, format!("{v:#?}")));
            }
            for (k, o) in self.road.opponents.iter().enumerate() {
                if let Some(i) = seat_index.get(k).copied().flatten() {
                    cars.push((i, format!("{:#?}", o.vehicle)));
                }
            }
            cars.sort_by_key(|c| c.0);
            for (i, t) in cars {
                let _ = writeln!(f, "=== car {i}\n{t}");
            }
        }
        if let Some(out) = self.net_dump.as_mut()
            && let Some((local, seat_index)) = dump_index
        {
            Self::net_dump_tick(out, local, &seat_index, v, &self.road.opponents, self.tick);
            // **Test glue:** the traffic cars (rows `100 + i`, the body's state) and the shared LCG's
            // state (row 900), so two machines' agreement covers what the traffic AI drew
            if let Some(tr) = self.road.traffic.as_ref() {
                use std::io::Write;
                for (i, (c, b)) in tr.cars.iter().zip(tr.bodies.iter()).enumerate() {
                    let mut f: Vec<f32> = Vec::new();
                    f.extend(b.position.to_array());
                    f.extend(b.velocity.to_array());
                    f.extend(b.orientation.to_cols_array());
                    f.extend(b.angular_velocity.to_array());
                    f.push(b.rpm);
                    f.push(if c.active { 1.0 } else { 0.0 });
                    let bits: Vec<String> = f.iter().map(|x| format!("{:08x}", x.to_bits())).collect();
                    let _ = writeln!(out, "{},{},{},{}", self.tick, 100 + i, bits.join(","), c.slice);
                }
            }
            {
                use std::io::Write;
                let _ = writeln!(out, "{},900,{:08x},0", self.tick, nfs_game::rng::state());
            }
        }
    }
}
