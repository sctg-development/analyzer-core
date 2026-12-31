//! Command line of `debug-card`. The work is done in the library.
//!
//! Two commands, and never one that does both: `prepare` only creates files, `write` is the only one
//! that can destroy something. Between them, the technician reads the report and can still use another
//! program to write the card, such as Raspberry Pi Imager.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use clap::{Parser, Subcommand, ValueEnum};
use debug_card::access::HOST_ALIAS;
use debug_card::network::{Network, StaticAddress};
use debug_card::prepare::{Request, prepare};
use debug_card::{Error, Result, disk, expiry};

// The `///` comments below are the text of --help: they are written for the technician.

/// Prepares the SD card that a technician uses to find a fault in an instrument on site.
///
/// The original card of the customer is never used nor changed.
#[derive(Parser)]
#[command(name = "debug-card", version)]
/// Command line.
struct Cli {
    #[command(subcommand)]
    command: Task,
}

/// How the card gets its address.
#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    /// Given by the network.
    Dhcp,
    /// Fixed: also needs --address, --gateway and --dns.
    Static,
}

/// What the technician wants to do.
#[derive(Subcommand)]
enum Task {
    /// Makes the image of one card, for one intervention. It holds secrets: erase it afterwards.
    Prepare {
        /// Debug image of the release (.img.xz or .img).
        #[arg(long)]
        image: PathBuf,
        /// Configuration copied from the instrument (.toml, .yaml or .json). Its secrets are replaced.
        #[arg(long)]
        config: PathBuf,
        /// Folder of data copied from the instrument, such as its calibration tables.
        #[arg(long)]
        data: Option<PathBuf>,
        /// Field of the configuration that is not a secret although its name looks like one.
        #[arg(long = "keep-field", value_name = "FIELD")]
        keep_fields: Vec<String>,
        /// SSH public key of the technician (.pub).
        #[arg(long)]
        ssh_key: PathBuf,
        /// File with the token of the Cloudflare tunnel of this intervention.
        #[arg(long)]
        tunnel: Option<PathBuf>,
        /// Also accept the technician from the network of the site.
        #[arg(long)]
        lan: bool,
        /// Address of the card on the wired network of the site.
        // No default: a wrong guess is only seen on site.
        #[arg(long, value_enum)]
        network: Mode,
        /// Fixed address with its prefix, such as 192.0.2.10/24.
        #[arg(long)]
        address: Option<String>,
        /// Router of the fixed address.
        #[arg(long)]
        gateway: Option<Ipv4Addr>,
        /// Name server of the fixed address. Can be repeated.
        #[arg(long)]
        dns: Vec<Ipv4Addr>,
        /// The card closes after this time: 14d, 48h...
        #[arg(long)]
        expires: String,
        /// Image to create.
        #[arg(long)]
        output: PathBuf,
    },
    /// Writes a prepared image on a card. EVERYTHING on this card is lost.
    Write {
        /// Image made by `prepare`.
        #[arg(long)]
        image: PathBuf,
        /// Whole disk of the card, such as /dev/disk4 or /dev/sdb.
        #[arg(long)]
        // Never found by the tool itself: a guess could be the disk of the technician.
        device: PathBuf,
        /// Needed: says that the content of the card can be lost.
        #[arg(long, required = true)]
        erase_device: bool,
    },
}

/// Joins the options of the network, and refuses those that would be ignored in silence.
fn network(
    mode: Mode,
    address: Option<String>,
    gateway: Option<Ipv4Addr>,
    dns: &[Ipv4Addr],
) -> Result<Network> {
    match (mode, address, gateway) {
        // Nothing to give: the site decides.
        (Mode::Dhcp, None, None) if dns.is_empty() => Ok(Network::Dhcp),
        // An address that is not used would let the technician believe that it is.
        (Mode::Dhcp, ..) => Err(Error::new(
            "--address, --gateway and --dns are only for --network static",
        )),
        // The name servers are checked with the rest of the address.
        (Mode::Static, Some(address), Some(gateway)) => {
            StaticAddress::new(&address, gateway, dns).map(Network::Static)
        }
        (Mode::Static, ..) => Err(Error::new(
            "--network static needs --address, --gateway and --dns",
        )),
    }
}

/// Runs the command, and says what the technician must know or check.
fn run(command: Task) -> Result<()> {
    match command {
        // Named one by one: a new option that is forgotten here does not compile.
        Task::Prepare {
            image,
            config,
            data,
            keep_fields,
            ssh_key,
            tunnel,
            lan,
            network: mode,
            address,
            gateway,
            dns,
            expires,
            output,
        } => {
            // The two parts that are read from a text come first, so that a typing error costs no time.
            let request = Request {
                network: network(mode, address, gateway, &dns)?,
                expires: expiry::duration(&expires)?,
                image,
                config,
                data,
                keep_fields,
                ssh_key,
                tunnel,
                lan,
                output,
            };
            let report = prepare(&request, SystemTime::now())?;
            // The list to read again: a secret with an unusual name would be missing from it.
            println!(
                "Secrets of the customer replaced: {}",
                report.replaced.len()
            );
            report
                .replaced
                .iter()
                .for_each(|field| println!("  {field}"));
            // Said, and not only done: a missing table explains a difference with the instrument.
            if !report.skipped.is_empty() {
                println!("Files that are not on the card:");
                report.skipped.iter().for_each(|file| println!("  {file}"));
            }
            // The same form as in the question of SSH at a first connection.
            println!("Identity of the card: {}", report.fingerprint);
            println!("The card closes on {}", expiry::readable(report.expires));
            println!("Prepared: {}", request.output.display());
            println!(
                "It holds the key of the tunnel and the identity of the card: erase it once the card is written."
            );
            // The path may hold spaces. SSH then recognizes this card, and only this one.
            let known = report.known_hosts.display();
            let common =
                format!("ssh -o HostKeyAlias={HOST_ALIAS} -o UserKnownHostsFile=\"{known}\"");
            // Two complete commands to copy, without the name of the tunnel: this tool does not know it.
            if request.tunnel.is_some() {
                println!(
                    "Tunnel: {common} -o ProxyCommand=\"cloudflared access ssh --hostname %h\" debug@NAME-OF-THE-TUNNEL"
                );
            }
            if request.lan {
                println!("On site: {common} debug@ADDRESS-OF-THE-CARD");
            }
            Ok(())
        }
        Task::Write { image, device, .. } => {
            // The question goes to the error output: it stays visible when the other one is sent to a file.
            disk::write_card(
                &image,
                &device,
                &mut std::io::stdin().lock(),
                &mut std::io::stderr(),
            )?;
            println!("Written and compared. Remove the card properly before taking it out.");
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // A sentence and no trace of the program: the reader is on a site, in a hurry.
            eprintln!("debug-card: {error}");
            ExitCode::FAILURE
        }
    }
}
