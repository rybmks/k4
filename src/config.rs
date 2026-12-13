use crate::simulation::SimulationConfig;
use serde::Deserialize;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    pub system: SimulationConfig,
    pub experiment: ExperimentConfig,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperimentConfig {
    pub replications: usize,
    pub base_seed: u64,
    pub output_csv: String,
}

impl AppConfig {
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let contents = fs::read_to_string(path)
            .map_err(|error| format!("Не вдалося прочитати {}: {error}", path.display()))?;
        let config: Self = toml::from_str(&contents).map_err(|error| {
            format!(
                "Помилка в конфігураційному файлі {}: {error}",
                path.display()
            )
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.system.validate()?;
        if self.experiment.replications == 0 {
            return Err("Кількість реплікацій має бути більшою за нуль.".into());
        }
        if self.experiment.output_csv.trim().is_empty() {
            return Err("У конфігурації потрібно вказати шлях output_csv.".into());
        }
        Ok(())
    }
}
