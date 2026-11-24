use deplj::host_preflight::{HostPreflightReport, K3S_VERSION};

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [command] if command == "preflight" => print_report(false),
        [command, format] if command == "preflight" && format == "--json" => print_report(true),
        [command] if command == "version" => println!(
            "deplj-host-helper {} (k3s {K3S_VERSION})",
            env!("CARGO_PKG_VERSION")
        ),
        _ => {
            eprintln!(
                "usage: deplj-host-helper preflight [--json]\n       deplj-host-helper version"
            );
            std::process::exit(64);
        }
    }
}

fn print_report(json: bool) {
    let report = HostPreflightReport::collect();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("preflight report serializes")
        );
    } else {
        println!("DEPLj Full host preflight\n");
        for check in &report.checks {
            println!(
                "[{:<7}] {:<34} {}",
                format!("{:?}", check.status).to_uppercase(),
                check.label,
                check.detail
            );
            if let Some(remediation) = check.remediation {
                println!("          fix: {remediation}");
            }
        }
        println!(
            "\nPinned k3s: {}\nReady: {}\nNo host changes were made.",
            report.target.version, report.ready
        );
    }
    if !report.ready {
        std::process::exit(2);
    }
}
