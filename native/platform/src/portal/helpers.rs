use super::*;
/// Whether a `NameOwnerChanged` means the portal that holds our session went away or was
/// replaced. A name that only appears (no old owner) took nothing with it. Of the desktop's
/// backends only `holders`, those that serve the session's portal, count: another one (the GTK
/// backend next to GNOME's, say) restarting takes nothing with it (Issue #425). With no holders
/// known, every backend counts.
pub fn portal_owner_lost(name: &str, old_owner: &str, holders: &[String]) -> bool {
    let backend =
        is_backend(name) && (holders.is_empty() || holders.iter().any(|holder| holder == name));
    (name == DESTINATION || backend) && !old_owner.is_empty()
}

fn is_backend(name: &str) -> bool {
    name.strip_prefix(BACKENDS)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The running backends that implement `interface` (`org.freedesktop.impl.portal.<name>`), read
/// from their introspection data. Empty when nothing could be read.
pub async fn backends_with(connection: &Connection, interface: &str) -> Vec<String> {
    let names = connection
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListNames",
            &(),
        )
        .await
        .ok()
        .and_then(|reply| reply.body().deserialize::<Vec<String>>().ok())
        .unwrap_or_default();
    let declared = format!("<interface name=\"{interface}\"");
    let mut holders = Vec::new();
    for name in names.into_iter().filter(|name| is_backend(name)) {
        let data = connection
            .call_method(
                Some(name.as_str()),
                DESKTOP,
                Some("org.freedesktop.DBus.Introspectable"),
                "Introspect",
                &(),
            )
            .await
            .ok()
            .and_then(|reply| reply.body().deserialize::<String>().ok());
        if data.is_some_and(|data| data.contains(&declared)) {
            holders.push(name);
        }
    }
    holders
}

/// How long the backends may take to say what they implement. Past it, every backend counts.
pub const HOLDERS_TIMEOUT: Duration = Duration::from_secs(2);

/// The session a `CreateSession` response names.
pub(super) fn session_handle(
    results: &HashMap<String, OwnedVariant>,
) -> Result<OwnedObjectPath, Error> {
    let handle = match results.get("session_handle").map(|value| &**value) {
        Some(Variant::Str(path)) => path.as_str().to_owned(),
        Some(Variant::ObjectPath(path)) => path.as_str().to_owned(),
        _ => return Err(Error::Request),
    };
    OwnedObjectPath::try_from(handle).map_err(|_| Error::Request)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn results(entries: Vec<(&str, Variant<'_>)>) -> HashMap<String, OwnedVariant> {
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), OwnedVariant::try_from(value).unwrap()))
            .collect()
    }

    #[test]
    fn a_session_handle_is_a_path_as_text_or_as_a_path() {
        let path = "/org/freedesktop/portal/desktop/session/1_42/astarot_cast_7_2";
        let as_text = results(vec![("session_handle", Variant::from(path))]);
        assert_eq!(session_handle(&as_text).unwrap().as_str(), path);
        let as_path = results(vec![(
            "session_handle",
            Variant::from(zbus::ObjectPath::try_from(path).unwrap()),
        )]);
        assert_eq!(session_handle(&as_path).unwrap().as_str(), path);
        assert!(session_handle(&results(vec![])).is_err());
        assert!(
            session_handle(&results(vec![(
                "session_handle",
                Variant::from("not a path")
            )]))
            .is_err()
        );
    }

    #[test]
    fn a_lost_or_replaced_portal_or_backend_ends_the_session() {
        assert!(portal_owner_lost(DESTINATION, ":1.48", &[]));
        assert!(portal_owner_lost(
            "org.freedesktop.impl.portal.desktop.kde",
            ":1.60",
            &[]
        ));
        assert!(portal_owner_lost(
            "org.freedesktop.impl.portal.desktop.gnome",
            ":1.61",
            &[]
        ));
        // A name that appears for the first time took no session with it.
        assert!(!portal_owner_lost(DESTINATION, "", &[]));
        assert!(!portal_owner_lost(
            "org.freedesktop.impl.portal.desktop.kde",
            "",
            &[]
        ));
        assert!(!portal_owner_lost(
            "org.freedesktop.impl.portal.desktopx",
            ":1.62",
            &[]
        ));
        assert!(!portal_owner_lost("org.kde.kglobalaccel", ":1.10", &[]));
    }

    #[test]
    fn only_the_backend_that_serves_the_portal_ends_the_session() {
        let holders = ["org.freedesktop.impl.portal.desktop.gnome".to_owned()];
        assert!(portal_owner_lost(
            "org.freedesktop.impl.portal.desktop.gnome",
            ":1.61",
            &holders
        ));
        assert!(!portal_owner_lost(
            "org.freedesktop.impl.portal.desktop.gtk",
            ":1.62",
            &holders
        ));
        // The frontend itself always counts.
        assert!(portal_owner_lost(DESTINATION, ":1.48", &holders));
    }
}
