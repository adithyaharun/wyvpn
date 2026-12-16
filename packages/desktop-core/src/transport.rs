use wyvpn_ipc::Transport;

const PREFERENCE: [Transport; 2] = [Transport::OpenVpn, Transport::WireGuard];

pub fn transport_choices(transports: &[Transport]) -> Vec<Transport> {
    PREFERENCE
        .into_iter()
        .filter(|transport| transports.contains(transport))
        .collect()
}

pub fn default_transport(transports: &[Transport]) -> Option<Transport> {
    transport_choices(transports).first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_only_openvpn_for_an_openvpn_only_profile() {
        assert_eq!(
            transport_choices(&[Transport::OpenVpn]),
            [Transport::OpenVpn]
        );
        assert_eq!(
            default_transport(&[Transport::OpenVpn]),
            Some(Transport::OpenVpn)
        );
    }

    #[test]
    fn lists_openvpn_first_and_defaults_to_it_when_both_are_available() {
        let both = [Transport::WireGuard, Transport::OpenVpn];
        assert_eq!(
            transport_choices(&both),
            [Transport::OpenVpn, Transport::WireGuard]
        );
        assert_eq!(default_transport(&both), Some(Transport::OpenVpn));
    }

    #[test]
    fn defaults_to_wireguard_when_the_profile_has_no_openvpn() {
        assert_eq!(
            transport_choices(&[Transport::WireGuard]),
            [Transport::WireGuard]
        );
        assert_eq!(
            default_transport(&[Transport::WireGuard]),
            Some(Transport::WireGuard)
        );
    }

    #[test]
    fn leaves_the_choice_to_the_daemon_when_the_profile_lists_no_transports() {
        assert!(transport_choices(&[]).is_empty());
        assert_eq!(default_transport(&[]), None);
    }

    #[test]
    fn drops_duplicates() {
        assert_eq!(
            transport_choices(&[Transport::OpenVpn, Transport::OpenVpn]),
            [Transport::OpenVpn]
        );
    }
}
