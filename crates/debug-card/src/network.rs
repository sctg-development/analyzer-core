//! Address of the card on the wired network of the site.

use std::net::Ipv4Addr;

use crate::{Error, Result};

/// How the card gets its address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Network {
    /// Given by the network of the site.
    Dhcp,
    /// Given by the IT department of the site.
    Static(StaticAddress),
}

/// A fixed address. IPv4 only: this is what the instruments use on site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticAddress {
    /// Address of the card.
    address: Ipv4Addr,
    /// Length of the prefix, from 1 to 30.
    prefix: u8,
    /// Router: the tunnel needs it.
    gateway: Ipv4Addr,
    /// Name servers, at least one: the tunnel is reached by its name.
    dns: Vec<Ipv4Addr>,
}

impl StaticAddress {
    /// Checks and joins the parts of a fixed address.
    ///
    /// # Arguments
    ///
    /// * `address` - with its prefix, such as `192.0.2.10/24`
    ///
    /// # Errors
    ///
    /// An impossible address, a router that the card could not reach, or no name server. Better here than on site.
    pub fn new(address: &str, gateway: Ipv4Addr, dns: &[Ipv4Addr]) -> Result<Self> {
        let error = || Error::new("the address needs its prefix, such as 192.0.2.10/24");
        let (ip, prefix) = address.split_once('/').ok_or_else(error)?;
        let ip: Ipv4Addr = ip.parse().map_err(|_| error())?;
        let prefix: u8 = prefix.parse().map_err(|_| error())?;
        // 31 and 32 leave no place for a router and a card in the same network.
        if !(1..=30).contains(&prefix) {
            return Err(error());
        }
        let mask = u32::MAX << (32 - prefix);
        let (host, network) = (ip.to_bits() & !mask, ip.to_bits() & mask);
        if host == 0 || host == !mask {
            return Err(Error::new(
                "this is the address of the whole network, not the one of a computer",
            ));
        }
        if gateway.to_bits() & mask != network || gateway == ip {
            return Err(Error::new(
                "the gateway must be another address of the same network",
            ));
        }
        if dns.is_empty() {
            return Err(Error::new("a fixed address needs at least one name server"));
        }
        Ok(Self {
            address: ip,
            prefix,
            gateway,
            dns: dns.to_vec(),
        })
    }

    /// The same, as a connection file of NetworkManager. Made here so that no script of the card has to
    /// understand an address.
    pub fn connection(&self) -> String {
        let dns: String = self.dns.iter().map(|server| format!("{server};")).collect();
        format!(
            "[connection]\nid=debug-card\ntype=ethernet\nautoconnect-priority=100\n\n\
             [ipv4]\nmethod=manual\naddress1={}/{},{}\ndns={dns}\n\n\
             [ipv6]\nmethod=disabled\n",
            self.address, self.prefix, self.gateway
        )
    }
}
