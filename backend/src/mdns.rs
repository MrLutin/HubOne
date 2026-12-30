use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::{
    net::{IpAddr, UdpSocket},
    time::Duration,
};

pub fn start(hostname: String, port: u16) -> Result<(), String> {
    validate_hostname(&hostname)?;

    let daemon = ServiceDaemon::new().map_err(|error| error.to_string())?;
    tokio::spawn(async move {
        let mut announced_ip = None;
        loop {
            match lan_ipv4() {
                Ok(ip) if announced_ip != Some(ip) => {
                    let host = format!("{}.", hostname.trim_end_matches('.'));
                    match ServiceInfo::new(
                        "_https._tcp.local.",
                        "HubOne",
                        &host,
                        ip,
                        port,
                        &[("path", "/")][..],
                    ) {
                        Ok(service) => match daemon.register(service) {
                            Ok(()) => {
                                eprintln!("HubOne mDNS annonce https://{hostname} sur {ip}:{port}");
                                announced_ip = Some(ip);
                            }
                            Err(error) => {
                                eprintln!("Impossible d’annoncer HubOne en mDNS : {error}")
                            }
                        },
                        Err(error) => eprintln!("Configuration mDNS HubOne invalide : {error}"),
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    if announced_ip.take().is_some() {
                        if let Err(unregister_error) =
                            daemon.unregister("HubOne._https._tcp.local.")
                        {
                            eprintln!(
                                "Impossible de retirer l’annonce mDNS HubOne : {unregister_error}"
                            );
                        }
                        eprintln!("HubOne mDNS attend une adresse LAN : {error}");
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
    Ok(())
}

pub fn validate_hostname(hostname: &str) -> Result<(), String> {
    let labels = hostname.split('.').collect::<Vec<_>>();
    if !hostname.ends_with(".local")
        || hostname.ends_with(".local.")
        || labels.len() < 2
        || labels.iter().any(|label| {
            label.is_empty()
                || label.len() > 63
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                || label.starts_with('-')
                || label.ends_with('-')
        })
    {
        return Err(
            "HUBONE_HOSTNAME doit être un nom mDNS valide, par exemple hubone.local.".into(),
        );
    }
    Ok(())
}

fn lan_ipv4() -> Result<IpAddr, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|error| error.to_string())?;
    socket
        .connect("192.0.2.1:80")
        .map_err(|error| error.to_string())?;
    let address = socket.local_addr().map_err(|error| error.to_string())?.ip();
    if address.is_unspecified() || address.is_loopback() {
        return Err("aucune adresse LAN utilisable".into());
    }
    Ok(address)
}
