use std::fs;
use std::path::{Path, PathBuf};

use crate::workers::error::WorkerError;

macro_rules! embedded {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_str!(concat!("../../harness/", $name)))),*]
    };
}

const FILES: [(&str, &str); 90] = embedded![
    "build/manifest.ts",
    "harness.ts",
    "modules/commonjs.ts",
    "modules/externals.ts",
    "modules/graph.ts",
    "modules/instances.ts",
    "observe/carriers.ts",
    "observe/inputs.ts",
    "observe/package-users.ts",
    "package.json",
    "parse.ts",
    "protocol.ts",
    "realm/clock-reads.ts",
    "realm/clock.ts",
    "realm/defines.ts",
    "realm/fingerprint.ts",
    "realm/pending-work.ts",
    "realm/timers.ts",
    "realm/virtual-clock.ts",
    "run/baseline.ts",
    "run/clean-instance.ts",
    "run/evidence.ts",
    "run/life-cycle.ts",
    "run/reach.ts",
    "run/spec-file.ts",
    "run/switch.ts",
    "serve.ts",
    "settings/defines.ts",
    "settings/machine.ts",
    "settings/project-settings.ts",
    "settings/resolve.ts",
    "settings/test-files.ts",
    "settings/vitest-config.ts",
    "stock/installed-vitest.ts",
    "stock/instance.ts",
    "stock/lane.ts",
    "stock/plugin/auxiliary-workers.ts",
    "stock/plugin/cache-directory.ts",
    "stock/plugin/completeness.ts",
    "stock/plugin/instrumentation.ts",
    "stock/plugin/instrumented-source.ts",
    "stock/plugin/optimizer.ts",
    "stock/plugin/plugin.ts",
    "stock/plugin/switch.ts",
    "stock/plugin/test-projects.ts",
    "stock/pool/choose-pool.ts",
    "stock/pool/kept-worker.ts",
    "stock/pool/messages.ts",
    "stock/pool/probe/loads.ts",
    "stock/pool/probe/process-traces.ts",
    "stock/pool/probe/start-check.spec.ts",
    "stock/pool/probe/visits.ts",
    "stock/pool/renewal/memory.ts",
    "stock/pool/renewal/packages.ts",
    "stock/pool/renewal/preload.ts",
    "stock/pool/renewal/process-state.ts",
    "stock/pool/renewal/properties.ts",
    "stock/pool/renewal/renewed-worker.ts",
    "stock/pool/renewal/timers.ts",
    "stock/pool/renewal/vitest-state.ts",
    "stock/pool/spec-run.ts",
    "stock/pool/start-check.ts",
    "stock/pool/worker-reuse.ts",
    "stock/run/baseline.ts",
    "stock/run/batch.ts",
    "stock/run/clock-notes.ts",
    "stock/run/concurrent-units.ts",
    "stock/run/evidence.ts",
    "stock/run/failures.ts",
    "stock/run/host.ts",
    "stock/run/plan.ts",
    "stock/run/setup.ts",
    "stock/run/test-bodies.ts",
    "stock/run/test-ids.ts",
    "stock/run/visit.ts",
    "stock/settings/imports.ts",
    "stock/settings/resolve.ts",
    "stock/snapshot/file-snapshot.ts",
    "stock/snapshot/fork.ts",
    "stock/step-overrun.ts",
    "stock/worker.ts",
    "vitest/environment.ts",
    "vitest/location.ts",
    "vitest/project-vitest.ts",
    "vitest/session.ts",
    "vitest/snapshots.ts",
    "vitest/spec-api.ts",
    "vitest/task-utilities.ts",
    "vitest/test-signals.ts",
    "worker.ts",
];

pub struct HarnessFiles {
    directory: PathBuf,
}

impl HarnessFiles {
    pub fn write(directory: PathBuf) -> Result<Self, WorkerError> {
        for (name, text) in FILES {
            let path = directory.join(name);
            let parent = path.parent().unwrap_or(&directory);
            fs::create_dir_all(parent).map_err(|error| WorkerError::file(parent, error))?;
            fs::write(&path, text).map_err(|error| WorkerError::file(&path, error))?;
        }
        Ok(Self { directory })
    }

    pub fn worker(&self) -> PathBuf {
        self.program("worker.ts")
    }

    pub fn settings_resolver(&self) -> PathBuf {
        self.program("settings/resolve.ts")
    }

    pub fn stock_worker(&self) -> PathBuf {
        self.program("stock/worker.ts")
    }

    pub fn stock_settings_resolver(&self) -> PathBuf {
        self.program("stock/settings/resolve.ts")
    }

    fn program(&self, name: impl AsRef<Path>) -> PathBuf {
        self.directory.join(name)
    }
}
