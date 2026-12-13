use clap::Parser;
use dorm_laundry_sim::{config::AppConfig, simulation::Simulator};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Parser)]
#[command(
    name = "dorm_laundry_sim",
    version,
    about = "Імітаційна модель пральні в гуртожитку"
)]
struct Cli {
    #[arg(short, long, value_name = "FILE", default_value = "config.toml")]
    config: PathBuf,
}

fn main() {
    if let Err(message) = run() {
        eprintln!("Помилка: {message}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let config = AppConfig::from_file(&cli.config)?;
    let output_path = resolve_output_path(&cli.config, &config.experiment.output_csv);

    let file = File::create(&output_path)
        .map_err(|error| format!("Не вдалося створити {}: {error}", output_path.display()))?;
    let mut output = BufWriter::new(file);
    writeln!(
        output,
        "replication,seed,arrival_rate_per_hour,washer_count,wash_duration_minutes,opening_hours,max_queue_length,handling_time_min_minutes,handling_time_max_minutes,arrivals,accepted,rejected,rejection_fraction,completed,completed_after_close,mean_wait_minutes,mean_queue_length_open,washer_utilization_open,simulation_end_minutes,max_queue_length_observed,min_service_duration_minutes,max_service_duration_minutes"
    )
    .map_err(|error| format!("Не вдалося записати CSV-заголовок: {error}"))?;

    for run_index in 0..config.experiment.replications {
        let seed = config.experiment.base_seed.wrapping_add(run_index as u64);
        let stats = Simulator::new(config.system.clone(), seed).run()?;
        writeln!(
            output,
            "{},{},{:.6},{},{:.3},{:.3},{},{:.3},{:.3},{},{},{},{:.6},{},{},{:.6},{:.6},{:.6},{:.6},{},{:.6},{:.6}",
            run_index + 1,
            seed,
            config.system.arrival_rate_per_hour,
            config.system.washer_count,
            config.system.wash_duration_minutes,
            config.system.opening_hours,
            config.system.max_queue_length,
            config.system.handling_time_min_minutes,
            config.system.handling_time_max_minutes,
            stats.arrivals,
            stats.accepted,
            stats.rejected,
            stats.rejection_fraction,
            stats.completed,
            stats.completed_after_close,
            stats.mean_wait_minutes,
            stats.mean_queue_length_open,
            stats.washer_utilization_open,
            stats.simulation_end_minutes,
            stats.max_queue_length_observed,
            stats.min_service_duration_minutes,
            stats.max_service_duration_minutes,
        )
        .map_err(|error| format!("Не вдалося записати результат реплікації: {error}"))?;
    }

    output
        .flush()
        .map_err(|error| format!("Не вдалося зберегти CSV-файл: {error}"))?;
    println!(
        "Виконано {} реплікацій. Результати записано у {}",
        config.experiment.replications,
        output_path.display()
    );
    Ok(())
}

fn resolve_output_path(config_path: &Path, configured_output: &str) -> PathBuf {
    let output = PathBuf::from(configured_output);
    if output.is_absolute() {
        return output;
    }

    let config_directory = config_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    config_directory.join(output)
}
