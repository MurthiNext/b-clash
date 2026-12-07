use std::{
    collections::{HashMap, hash_map::Entry},
    fs::File,
    io::{self, BufReader, BufWriter, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

use super::Context;
use crate::{
    domain::{Connections, TrafficTotals, Usage},
    i18n,
};

const SAVE_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Default)]
struct SeenConnection {
    upload: u64,
    download: u64,
    present: bool,
}

pub struct TrafficRecorder {
    path: PathBuf,
    active: HashMap<String, SeenConnection>,
    last_save: Instant,
    writable: bool,
    dirty: bool,
}

impl TrafficRecorder {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            active: HashMap::new(),
            last_save: Instant::now(),
            writable: false,
            dirty: false,
        }
    }

    pub fn load(&mut self, context: &Context, owns_instance: bool) {
        let result = match File::open(&self.path) {
            Ok(file) => serde_json::from_reader(BufReader::new(file))
                .map_err(|_| i18n::get("bclash.error.traffic_parse").to_owned()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(TrafficTotals::default()),
            Err(error) => Err(i18n::format("bclash.error.traffic_read", &[&error.kind()])),
        };
        self.writable = owns_instance && result.is_ok();
        self.last_save = Instant::now();
        context.update(|state| match result {
            Ok(totals) => state.traffic_history.update(Ok(totals)),
            Err(error) => {
                state.traffic_history.value = Some(TrafficTotals::default());
                state.traffic_history.error =
                    Some(i18n::format("bclash.traffic.memory_only", &[&error]));
            }
        });
    }

    pub fn record(&mut self, snapshot: &Connections, totals: &mut TrafficTotals) {
        for connection in &snapshot.connections {
            let (sample, opened) = match self.active.entry(connection.id.clone()) {
                Entry::Occupied(entry) => (entry.into_mut(), 0),
                Entry::Vacant(entry) => (entry.insert(SeenConnection::default()), 1),
            };
            let delta = Usage {
                upload: connection.upload.saturating_sub(sample.upload),
                download: connection.download.saturating_sub(sample.download),
                connections: opened,
            };
            sample.upload = sample.upload.max(connection.upload);
            sample.download = sample.download.max(connection.download);
            sample.present = true;
            if delta == Usage::default() {
                continue;
            }

            let host = connection.metadata.target_host().trim_end_matches('.');
            let outbound = connection.chains.first().map_or("", String::as_str);
            delta.add_to(&mut totals.processes, connection.metadata.process_name());
            delta.add_to(&mut totals.hosts, &host.to_ascii_lowercase());
            delta.add_to(&mut totals.outbounds, outbound);
            self.dirty = true;
        }
        self.active
            .retain(|_, sample| std::mem::take(&mut sample.present));
    }

    pub fn save_if_due(&mut self, context: &Context) {
        if self.last_save.elapsed() >= SAVE_INTERVAL {
            self.save(context);
        }
    }

    pub fn finish_session(&mut self, context: &Context) {
        self.save(context);
        self.active.clear();
    }

    fn save(&mut self, context: &Context) {
        if !self.writable || !self.dirty {
            return;
        }
        self.last_save = Instant::now();
        let totals = context
            .state()
            .traffic_history
            .value
            .clone()
            .unwrap_or_default();
        let error = self
            .write(&totals)
            .err()
            .map(|error| i18n::format("bclash.error.traffic_save", &[&error.kind()]));
        self.dirty = error.is_some();
        context.update(|state| state.traffic_history.error = error);
    }

    fn write(&self, totals: &TrafficTotals) -> io::Result<()> {
        let directory = self
            .path
            .parent()
            .expect("Traffic history has a parent directory");
        let mut staged = tempfile::NamedTempFile::new_in(directory)?;
        {
            let mut writer = BufWriter::new(staged.as_file_mut());
            serde_json::to_writer(&mut writer, totals)?;
            writer.flush()?;
        }
        staged.as_file().sync_all()?;
        staged.persist(&self.path).map_err(|error| error.error)?;
        Ok(())
    }
}
