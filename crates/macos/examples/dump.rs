//! Samples the machine and prints what the macOS adapter sees, for comparison with system tools.
//!
//! Usage: `cargo run --release -p monitor-macos --example dump [-- --ticks N --top N]`
//! Samples `N` times (default 2), one second apart, on a background thread (as the app does),
//! then prints the last snapshot with timings. `--top N` sets how many groups are listed.

use std::time::{Duration, Instant};

use monitor_core::format::{bytes, duration, percent, rate, temperature};
use monitor_core::{
    CoreKind, GroupKind, Sampler, Snapshot, Sort, SortColumn, group_processes, sort_groups,
};
use monitor_macos::MacSampler;

fn main() {
    let ticks = arg_value("--ticks").unwrap_or(2).max(1);
    let top = arg_value("--top").unwrap_or(15);

    // The sampler is created and used on one background thread, as in the app.
    let worker = std::thread::spawn(move || {
        let created = Instant::now();
        let mut sampler = MacSampler::new();
        println!(
            "MacSampler::new took {:.1} ms",
            created.elapsed().as_secs_f64() * 1e3
        );

        let mut timings = Vec::with_capacity(ticks);
        let mut last = Snapshot::default();
        for i in 0..ticks {
            let started = Instant::now();
            last = sampler.sample();
            let took = started.elapsed();
            timings.push(took);
            println!(
                "tick {}: sample() {:.2} ms",
                i + 1,
                took.as_secs_f64() * 1e3
            );
            if i + 1 < ticks {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        (last, timings)
    });
    let (last, timings) = worker.join().expect("sampler thread panicked");

    print_snapshot(&last, top);

    let total: Duration = timings.iter().sum();
    let avg = total.as_secs_f64() * 1e3 / timings.len() as f64;
    println!(
        "\nsample() average over {} ticks: {avg:.2} ms",
        timings.len()
    );
}

fn arg_value(flag: &str) -> Option<usize> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == flag {
            return args.next()?.parse().ok();
        }
    }
    None
}

fn print_snapshot(s: &Snapshot, top: usize) {
    let cpu = &s.cpu;
    println!("\n== CPU: {}", cpu.brand);
    println!(
        "total {:.1}%   uptime {}   processes {}   threads {}",
        cpu.total_percent,
        duration(cpu.uptime_secs),
        cpu.process_count,
        cpu.thread_count.map_or("—".to_string(), |t| t.to_string())
    );
    println!(
        "temps: efficiency {}   performance {}",
        temperature(cpu.efficiency_temp_c),
        temperature(cpu.performance_temp_c)
    );
    for core in &cpu.cores {
        let kind = match core.kind {
            CoreKind::Efficiency => "E",
            CoreKind::Performance => "P",
            CoreKind::Unknown => "?",
        };
        println!(
            "  core {:>2} [{kind}] {:>6.1}%",
            core.id, core.usage_percent
        );
    }

    let m = &s.memory;
    println!("\n== Memory");
    println!(
        "total {}   used {}   app {}   wired {}   compressed {}   cached {}",
        bytes(m.total),
        bytes(m.used),
        bytes(m.app),
        bytes(m.wired),
        bytes(m.compressed),
        bytes(m.cached)
    );
    println!("swap {} / {}", bytes(m.swap_used), bytes(m.swap_total));

    let n = &s.network;
    println!("\n== Network");
    println!(
        "{} ({}) {}   rx {}   tx {}   total rx {} tx {}",
        n.display_name.as_deref().unwrap_or("—"),
        n.interface.as_deref().unwrap_or("—"),
        n.ipv4.as_deref().unwrap_or("—"),
        rate(n.rx_bps),
        rate(n.tx_bps),
        bytes(n.rx_total),
        bytes(n.tx_total)
    );

    println!("\n== GPU");
    match &s.gpu {
        Some(g) => println!(
            "{} ({} cores)   usage {:.1}%   renderer {}   tiler {}   mem {} / {}   temp {}",
            g.name,
            g.core_count.map_or("—".to_string(), |c| c.to_string()),
            g.usage_percent,
            percent(g.renderer_percent),
            percent(g.tiler_percent),
            g.memory_used.map_or("—".to_string(), bytes),
            g.memory_allocated.map_or("—".to_string(), bytes),
            temperature(g.temp_c)
        ),
        None => println!("—"),
    }

    println!(
        "\n== Top {top} groups by CPU ({} processes)",
        s.processes.len()
    );
    let mut groups = group_processes(&s.processes);
    sort_groups(
        &mut groups,
        Sort {
            column: SortColumn::Cpu,
            descending: true,
        },
    );
    println!(
        "{:<42} {:<10} {:>8} {:>10} {:>7} {:>10} {:>10}",
        "name", "kind", "cpu", "memory", "gpu", "net rx", "net tx"
    );
    for g in groups.iter().take(top) {
        let kind = match g.kind {
            GroupKind::App => "app",
            GroupKind::Background => "background",
        };
        println!(
            "{:<42} {:<10} {:>8} {:>10} {:>7} {:>10} {:>10}",
            truncate(&g.name, 42),
            kind,
            percent(g.usage.cpu_percent),
            g.usage.memory_bytes.map_or("—".to_string(), bytes),
            percent(g.usage.gpu_percent),
            g.usage.net_rx_bps.map_or("—".to_string(), rate),
            g.usage.net_tx_bps.map_or("—".to_string(), rate),
        );
    }
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_string()
    } else {
        let head: String = text.chars().take(width - 1).collect();
        format!("{head}…")
    }
}
