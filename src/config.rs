use std::fs;
use std::io::{self, ErrorKind};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

const CONFIG_FILE: &str = "tsmutant.json";
const PACKAGE_FILE: &str = "package.json";

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectConfig {
    pub mutate: Option<Vec<String>>,
    pub jobs: Option<NonZeroUsize>,
    pub run_loop: Option<String>,
    pub load_mutants: Option<String>,
    pub evidence: Option<String>,
    pub report: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub no_cache: Option<bool>,
    pub min_score: Option<f64>,
    pub fail_on_survivors: Option<bool>,
    pub format: Option<String>,
}

#[derive(Deserialize)]
struct PackageManifest {
    tsmutant: Option<ProjectConfig>,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{}: {error}", path.display())]
    File { path: PathBuf, error: io::Error },
    #[error("{}: {error}", path.display())]
    Json {
        path: PathBuf,
        error: serde_json::Error,
    },
}

impl ProjectConfig {
    pub fn load(project_root: &Path) -> Result<Self, ConfigError> {
        if let Some(config) = read_json(project_root.join(CONFIG_FILE))? {
            return Ok(config);
        }
        let package: Option<PackageManifest> = read_json(project_root.join(PACKAGE_FILE))?;
        Ok(package
            .and_then(|package| package.tsmutant)
            .unwrap_or_default())
    }
}

fn read_json<T: DeserializeOwned>(path: PathBuf) -> Result<Option<T>, ConfigError> {
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ConfigError::File { path, error }),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| ConfigError::Json { path, error })
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn load(files: &[(&str, &str)]) -> Result<ProjectConfig, String> {
        let project = TempDir::new().unwrap();
        for (name, text) in files {
            fs::write(project.path().join(name), text).unwrap();
        }
        ProjectConfig::load(project.path()).map_err(|error| error.to_string())
    }

    fn with_jobs(jobs: usize) -> ProjectConfig {
        ProjectConfig {
            jobs: NonZeroUsize::new(jobs),
            ..ProjectConfig::default()
        }
    }

    #[test]
    fn each_field_is_read_from_the_config_file() {
        let text = r#"{
            "mutate": ["src/**", "lib/*.ts"],
            "jobs": 4,
            "runLoop": "fast",
            "loadMutants": "ignore",
            "evidence": "reaching",
            "report": "out/report.json",
            "cache": "out/cache",
            "noCache": false,
            "minScore": 82.5,
            "failOnSurvivors": true,
            "format": "compact"
        }"#;
        assert_eq!(
            load(&[("tsmutant.json", text)]),
            Ok(ProjectConfig {
                mutate: Some(vec!["src/**".into(), "lib/*.ts".into()]),
                jobs: NonZeroUsize::new(4),
                run_loop: Some("fast".into()),
                load_mutants: Some("ignore".into()),
                evidence: Some("reaching".into()),
                report: Some("out/report.json".into()),
                cache: Some("out/cache".into()),
                no_cache: Some(false),
                min_score: Some(82.5),
                fail_on_survivors: Some(true),
                format: Some("compact".into()),
            })
        );
    }

    #[test]
    fn the_package_field_is_read_when_there_is_no_config_file() {
        let package = r#"{ "name": "shop", "tsmutant": { "jobs": 2 } }"#;
        assert_eq!(load(&[("package.json", package)]), Ok(with_jobs(2)));
    }

    #[test]
    fn the_config_file_replaces_the_package_field() {
        let package = r#"{ "tsmutant": { "jobs": 2, "minScore": 80 } }"#;
        assert_eq!(
            load(&[
                ("tsmutant.json", r#"{ "jobs": 6 }"#),
                ("package.json", package)
            ]),
            Ok(with_jobs(6))
        );
    }

    #[test]
    fn a_project_without_config_gets_the_defaults() {
        assert_eq!(load(&[]), Ok(ProjectConfig::default()));
        assert_eq!(
            load(&[("package.json", r#"{ "name": "shop" }"#)]),
            Ok(ProjectConfig::default())
        );
    }

    #[test]
    fn an_unknown_field_is_an_error_that_names_the_file_and_the_field() {
        for (file, text) in [
            ("tsmutant.json", r#"{ "minscore": 80 }"#),
            ("package.json", r#"{ "tsmutant": { "minscore": 80 } }"#),
        ] {
            let error = load(&[(file, text)]).unwrap_err();
            assert!(error.contains(file), "{error}");
            assert!(error.contains("unknown field `minscore`"), "{error}");
        }
    }

    #[test]
    fn invalid_json_is_an_error_that_names_the_file() {
        for file in ["tsmutant.json", "package.json"] {
            let error = load(&[(file, "{ jobs: 2 }")]).unwrap_err();
            assert!(error.contains(file), "{error}");
        }
    }

    #[test]
    fn zero_jobs_is_an_error() {
        assert!(load(&[("tsmutant.json", r#"{ "jobs": 0 }"#)]).is_err());
    }

    #[test]
    fn a_config_file_that_cannot_be_read_does_not_fall_back_to_the_package_field() {
        let project = TempDir::new().unwrap();
        fs::create_dir(project.path().join("tsmutant.json")).unwrap();
        fs::write(
            project.path().join("package.json"),
            r#"{ "tsmutant": { "jobs": 2 } }"#,
        )
        .unwrap();
        assert!(matches!(
            ProjectConfig::load(project.path()),
            Err(ConfigError::File { .. })
        ));
    }
}
