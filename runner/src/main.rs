use clap::Parser;
use dorm_laundry_sim::{
    config::AppConfig,
    simulation::{SimulationStats, Simulator},
};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

const RUN_HEADER: &str = "replication,seed,arrival_rate_per_hour,washer_count,wash_duration_minutes,opening_hours,max_queue_length,handling_time_min_minutes,handling_time_max_minutes,arrivals,accepted,rejected,rejection_fraction,completed,completed_after_close,mean_wait_minutes,mean_queue_length_open,washer_utilization_open,simulation_end_minutes,max_queue_length_observed,min_service_duration_minutes,max_service_duration_minutes";
const COMBINED_HEADER: &str = "scenario,replication,seed,arrival_rate_per_hour,washer_count,wash_duration_minutes,opening_hours,max_queue_length,handling_time_min_minutes,handling_time_max_minutes,arrivals,accepted,rejected,rejection_fraction,completed,completed_after_close,mean_wait_minutes,mean_queue_length_open,washer_utilization_open,simulation_end_minutes,max_queue_length_observed,min_service_duration_minutes,max_service_duration_minutes";

#[derive(Debug, Parser)]
#[command(
    name = "dorm_laundry_runner",
    version,
    about = "Пакетний запуск експериментів моделі пральні"
)]
struct Cli {
    #[arg(short, long, value_name = "FILE")]
    config: Vec<PathBuf>,
    #[arg(long, value_name = "CSV")]
    all_runs: Option<PathBuf>,
    #[arg(long, value_name = "CSV")]
    summary: Option<PathBuf>,
}

#[derive(Clone)]
struct RunRow {
    scenario: String,
    replication: usize,
    seed: u64,
    arrival_rate_per_hour: f64,
    washer_count: usize,
    wash_duration_minutes: f64,
    opening_hours: f64,
    max_queue_length: usize,
    handling_time_min_minutes: f64,
    handling_time_max_minutes: f64,
    stats: SimulationStats,
}

fn main() {
    if let Err(message) = run() {
        eprintln!("Помилка: {message}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let configs = if cli.config.is_empty() {
        discover_configs()?
    } else {
        cli.config
    };
    if configs.is_empty() {
        return Err("Не знайдено TOML-конфігів для запуску.".into());
    }

    let research_dir = default_research_dir();
    let all_runs_path = cli
        .all_runs
        .unwrap_or_else(|| research_dir.join("all_runs.csv"));
    let summary_path = cli
        .summary
        .unwrap_or_else(|| research_dir.join("experiment_summary.csv"));

    let mut loaded = Vec::with_capacity(configs.len());
    let mut seen_seeds = HashSet::new();
    for path in configs {
        if !path.is_file() {
            return Err(format!("Конфіг не знайдено: {}", path.display()));
        }
        let config = AppConfig::from_file(&path)?;
        let scenario = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| format!("Не вдалося визначити назву сценарію: {}", path.display()))?
            .to_owned();
        for index in 0..config.experiment.replications {
            let seed = config.experiment.base_seed.wrapping_add(index as u64);
            if !seen_seeds.insert(seed) {
                return Err(format!(
                    "Seed {seed} повторюється. Для кожного конфігу задайте непересічний діапазон base_seed."
                ));
            }
        }
        loaded.push((path, scenario, config));
    }

    let mut all_rows = Vec::new();
    for (config_path, scenario, config) in &loaded {
        println!(
            "Запуск {scenario}: {} реплікацій, seed від {}",
            config.experiment.replications, config.experiment.base_seed
        );
        let mut scenario_rows = Vec::with_capacity(config.experiment.replications);
        for index in 0..config.experiment.replications {
            let seed = config.experiment.base_seed.wrapping_add(index as u64);
            let stats = Simulator::new(config.system.clone(), seed).run()?;
            scenario_rows.push(RunRow {
                scenario: scenario.clone(),
                replication: index + 1,
                seed,
                arrival_rate_per_hour: config.system.arrival_rate_per_hour,
                washer_count: config.system.washer_count,
                wash_duration_minutes: config.system.wash_duration_minutes,
                opening_hours: config.system.opening_hours,
                max_queue_length: config.system.max_queue_length,
                handling_time_min_minutes: config.system.handling_time_min_minutes,
                handling_time_max_minutes: config.system.handling_time_max_minutes,
                stats,
            });
        }
        let scenario_csv = resolve_output_path(config_path, &config.experiment.output_csv);
        write_rows(&scenario_csv, &scenario_rows, false)?;
        all_rows.extend(scenario_rows);
    }

    write_rows(&all_runs_path, &all_rows, true)?;
    write_summary(&summary_path, &all_rows)?;
    print_summary(&all_rows);
    println!("Усі результати: {}", all_runs_path.display());
    println!("Зведена статистика: {}", summary_path.display());
    Ok(())
}

fn default_research_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../research")
}

fn discover_configs() -> Result<Vec<PathBuf>, String> {
    let directory = default_research_dir();
    let entries = fs::read_dir(&directory)
        .map_err(|error| format!("Не вдалося прочитати {}: {error}", directory.display()))?;
    let mut configs = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect::<Vec<_>>();
    configs.sort();
    Ok(configs)
}

fn resolve_output_path(config_path: &Path, configured_output: &str) -> PathBuf {
    let output = PathBuf::from(configured_output);
    if output.is_absolute() {
        return output;
    }
    config_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(output)
}

fn write_rows(path: &Path, rows: &[RunRow], include_scenario: bool) -> Result<(), String> {
    create_parent(path)?;
    let file = File::create(path)
        .map_err(|error| format!("Не вдалося створити {}: {error}", path.display()))?;
    let mut output = BufWriter::new(file);
    writeln!(
        output,
        "{}",
        if include_scenario {
            COMBINED_HEADER
        } else {
            RUN_HEADER
        }
    )
    .map_err(|error| format!("Не вдалося записати заголовок {}: {error}", path.display()))?;
    for row in rows {
        let values = format!(
            "{},{},{:.6},{},{:.3},{:.3},{},{:.3},{:.3},{},{},{},{:.6},{},{},{:.6},{:.6},{:.6},{:.6},{},{:.6},{:.6}",
            row.replication,
            row.seed,
            row.arrival_rate_per_hour,
            row.washer_count,
            row.wash_duration_minutes,
            row.opening_hours,
            row.max_queue_length,
            row.handling_time_min_minutes,
            row.handling_time_max_minutes,
            row.stats.arrivals,
            row.stats.accepted,
            row.stats.rejected,
            row.stats.rejection_fraction,
            row.stats.completed,
            row.stats.completed_after_close,
            row.stats.mean_wait_minutes,
            row.stats.mean_queue_length_open,
            row.stats.washer_utilization_open,
            row.stats.simulation_end_minutes,
            row.stats.max_queue_length_observed,
            row.stats.min_service_duration_minutes,
            row.stats.max_service_duration_minutes,
        );
        if include_scenario {
            writeln!(output, "{},{}", csv_escape(&row.scenario), values)
        } else {
            writeln!(output, "{values}")
        }
        .map_err(|error| format!("Не вдалося записати рядок у {}: {error}", path.display()))?;
    }
    output
        .flush()
        .map_err(|error| format!("Не вдалося зберегти {}: {error}", path.display()))
}

fn write_summary(path: &Path, rows: &[RunRow]) -> Result<(), String> {
    create_parent(path)?;
    let file = File::create(path)
        .map_err(|error| format!("Не вдалося створити {}: {error}", path.display()))?;
    let mut output = BufWriter::new(file);
    writeln!(
        output,
        "scenario,metric,n,mean,sample_std_dev,standard_error"
    )
    .map_err(|error| format!("Не вдалося записати заголовок: {error}"))?;

    for scenario in unique_scenarios(rows) {
        for (metric, values) in metrics_for(scenario, rows) {
            let (mean, std_dev, standard_error) = summarize(&values);
            writeln!(
                output,
                "{},{},{},{:.6},{:.6},{:.6}",
                csv_escape(scenario),
                metric,
                values.len(),
                mean,
                std_dev,
                standard_error
            )
            .map_err(|error| format!("Не вдалося записати зведення: {error}"))?;
        }
    }
    output
        .flush()
        .map_err(|error| format!("Не вдалося зберегти {}: {error}", path.display()))
}

fn print_summary(rows: &[RunRow]) {
    for scenario in unique_scenarios(rows) {
        println!("\nСценарій: {scenario}");
        println!("Показник                         n       Середнє       s          SE");
        for (metric, values) in metrics_for(scenario, rows) {
            let (mean, std_dev, standard_error) = summarize(&values);
            println!(
                "{metric:<32} {:>3} {:>12.3} {:>10.3} {:>10.3}",
                values.len(),
                mean,
                std_dev,
                standard_error
            );
        }
    }
}

fn unique_scenarios(rows: &[RunRow]) -> Vec<&str> {
    let mut scenarios = rows
        .iter()
        .map(|row| row.scenario.as_str())
        .collect::<Vec<_>>();
    scenarios.sort_unstable();
    scenarios.dedup();
    scenarios
}

fn metrics_for(scenario: &str, rows: &[RunRow]) -> Vec<(&'static str, Vec<f64>)> {
    let selected = rows.iter().filter(|row| row.scenario == scenario);
    let mut arrivals = Vec::new();
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    let mut rejection_fraction = Vec::new();
    let mut completed = Vec::new();
    let mut completed_after_close = Vec::new();
    let mut mean_wait = Vec::new();
    let mut mean_queue = Vec::new();
    let mut utilization = Vec::new();
    let mut end_time = Vec::new();
    let mut max_queue = Vec::new();
    let mut min_service = Vec::new();
    let mut max_service = Vec::new();
    for row in selected {
        arrivals.push(row.stats.arrivals as f64);
        accepted.push(row.stats.accepted as f64);
        rejected.push(row.stats.rejected as f64);
        rejection_fraction.push(row.stats.rejection_fraction);
        completed.push(row.stats.completed as f64);
        completed_after_close.push(row.stats.completed_after_close as f64);
        mean_wait.push(row.stats.mean_wait_minutes);
        mean_queue.push(row.stats.mean_queue_length_open);
        utilization.push(row.stats.washer_utilization_open);
        end_time.push(row.stats.simulation_end_minutes);
        max_queue.push(row.stats.max_queue_length_observed as f64);
        min_service.push(row.stats.min_service_duration_minutes);
        max_service.push(row.stats.max_service_duration_minutes);
    }
    vec![
        ("arrivals", arrivals),
        ("accepted", accepted),
        ("rejected", rejected),
        ("rejection_fraction", rejection_fraction),
        ("completed", completed),
        ("completed_after_close", completed_after_close),
        ("mean_wait_minutes", mean_wait),
        ("mean_queue_length_open", mean_queue),
        ("washer_utilization_open", utilization),
        ("simulation_end_minutes", end_time),
        ("max_queue_length_observed", max_queue),
        ("min_service_duration_minutes", min_service),
        ("max_service_duration_minutes", max_service),
    ]
}

fn summarize(values: &[f64]) -> (f64, f64, f64) {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let std_dev = if values.len() < 2 {
        0.0
    } else {
        let sum_squared_deviations = values
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>();
        (sum_squared_deviations / (values.len() - 1) as f64).sqrt()
    };
    let standard_error = std_dev / (values.len() as f64).sqrt();
    (mean, std_dev, standard_error)
}

fn create_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            format!("Не вдалося створити каталог {}: {error}", parent.display())
        })?;
    }
    Ok(())
}

fn csv_escape(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}
