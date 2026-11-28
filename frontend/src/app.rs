//! Dioxus components for the reflexion frontend.
//!
//! The first vertical slices cover:
//!
//! - login against a configurable backend base URL,
//! - the device list, a device detail view and device approval,
//! - organization listing, creation and default-organization selection,
//! - registration token listing and creation,
//! - the member list and member invitation,
//! - the tunnel list.
//!
//! Navigation is a simple in-memory view state rather than a router:
//! the slice is a reference client for checking backend compatibility, and
//! deep links are not a requirement yet.

use crate::api::{ApiClient, ApiError, DEFAULT_BASE_URL};
use crate::models::mask_secret;
use crate::session::{default_store, Session};
use dioxus::prelude::*;

/// Which screen the shell is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum View {
    /// Device list.
    Devices,
    /// Read-only detail of one device, by backend identifier.
    DeviceDetail(String),
    /// Organization list.
    Organizations,
    /// Registration token list.
    Tokens,
    /// Member list.
    Members,
    /// Tunnel list.
    Tunnels,
}

/// Builds an authenticated client for a stored session.
///
/// Development builds accept the backend's self-signed localhost
/// certificate; this matches how the official backend is run locally.
fn client_for(session: &Session) -> ApiClient {
    let mut client = ApiClient::with_options(session.base_url.clone(), true);
    client.set_token(session.token.clone());
    client
}

/// Persists the session after an operation that may have rotated the
/// JWT (organization creation or selection).
///
/// The stored session keeps its base URL and user name; only the token
/// is replaced with the client's current one.
fn persist_rotated_session(
    session: Signal<Option<Session>>,
    client: &ApiClient,
    current: &Session,
) {
    let mut session = session;
    if let Some(token) = client.token() {
        if token != current.token {
            let updated = Session {
                base_url: current.base_url.clone(),
                token: token.to_string(),
                user_name: current.user_name.clone(),
            };
            default_store().save(&updated);
            session.set(Some(updated));
        }
    }
}

/// Ends the session when a fetch reports an authentication failure.
///
/// The backend's JWTs expire; without this, every screen would keep
/// showing the raw 401 error instead of returning to the login form.
fn expire_session_on_auth_error<T: 'static>(
    session: Signal<Option<Session>>,
    resource: Resource<Result<T, ApiError>>,
) {
    let mut session = session;
    use_effect(move || {
        if matches!(&*resource.read(), Some(Err(error)) if error.is_auth_error()) {
            default_store().clear();
            session.set(None);
        }
    });
}

/// Root component: shows the login screen until a session exists.
#[component]
pub fn App() -> Element {
    let session = use_context_provider(|| {
        Signal::new(default_store().load().filter(|stored: &Session| {
            // A stored session without a token cannot be resumed.
            !stored.token.is_empty()
        }))
    });

    rsx! {
        style { "{APP_CSS}" }
        div { class: "page",
            h1 { "reflexion" }
            match session.read().clone() {
                Some(active) => rsx! { Shell { session, active } },
                None => rsx! { LoginScreen { session } },
            }
        }
    }
}

/// Login form: backend base URL, user name and password.
#[component]
fn LoginScreen(session: Signal<Option<Session>>) -> Element {
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut base_url = use_signal(|| DEFAULT_BASE_URL.to_string());
    let mut error = use_signal(|| Option::<String>::None);
    let mut busy = use_signal(|| false);

    let onsubmit = move |event: FormEvent| {
        event.prevent_default();
        if *busy.read() {
            return;
        }
        busy.set(true);
        error.set(None);
        let credentials = (username.read().clone(), password.read().clone());
        let target = base_url.read().clone();
        spawn(async move {
            let mut client = ApiClient::with_options(target.clone(), true);
            match client.login(&credentials.0, &credentials.1).await {
                Ok(response) => {
                    let stored = Session {
                        base_url: target,
                        token: client.token().unwrap_or_default().to_string(),
                        user_name: response.name,
                    };
                    default_store().save(&stored);
                    session.set(Some(stored));
                }
                Err(problem) => {
                    error.set(Some(problem.to_string()));
                }
            }
            busy.set(false);
        });
    };

    rsx! {
        form { class: "card", onsubmit,
            h2 { "Log in" }
            label { "Backend URL"
                input {
                    value: "{base_url}",
                    oninput: move |event| base_url.set(event.value()),
                }
            }
            label { "User name (e-mail)"
                input {
                    value: "{username}",
                    oninput: move |event| username.set(event.value()),
                }
            }
            label { "Password"
                input {
                    r#type: "password",
                    value: "{password}",
                    oninput: move |event| password.set(event.value()),
                }
            }
            if let Some(message) = error.read().clone() {
                p { class: "error", "{message}" }
            }
            button { r#type: "submit", disabled: *busy.read(),
                if *busy.read() { "Logging in..." } else { "Log in" }
            }
        }
    }
}

/// Authenticated shell: header, navigation and the current view.
#[component]
fn Shell(session: Signal<Option<Session>>, active: Session) -> Element {
    let view = use_context_provider(|| Signal::new(View::Devices));
    let mut session = session;

    let logout = move |_| {
        default_store().clear();
        session.set(None);
    };

    rsx! {
        header { class: "bar",
            span { "Logged in as {active.user_name} ({active.base_url})" }
            button { onclick: logout, "Log out" }
        }
        nav { class: "bar",
            NavButton { view, target: View::Devices, label: "Devices" }
            NavButton { view, target: View::Organizations, label: "Organizations" }
            NavButton { view, target: View::Tokens, label: "Tokens" }
            NavButton { view, target: View::Members, label: "Members" }
            NavButton { view, target: View::Tunnels, label: "Tunnels" }
        }
        main {
            match view.read().clone() {
                View::Devices => rsx! { DeviceList { session, active: active.clone() } },
                View::DeviceDetail(id) => rsx! {
                    DeviceDetail { session, active: active.clone(), id }
                },
                View::Organizations => rsx! {
                    OrganizationList { session, active: active.clone() }
                },
                View::Tokens => rsx! { TokenList { session, active: active.clone() } },
                View::Members => rsx! { MemberList { session, active: active.clone() } },
                View::Tunnels => rsx! { TunnelList { session, active: active.clone() } },
            }
        }
    }
}

/// One navigation button; highlighted when its view is active.
#[component]
fn NavButton(view: Signal<View>, target: View, label: &'static str) -> Element {
    let mut view = view;
    let is_active = *view.read() == target;
    rsx! {
        button {
            class: if is_active { "nav active" } else { "nav" },
            onclick: move |_| view.set(target.clone()),
            "{label}"
        }
    }
}

/// Device list with a link into the detail view.
#[component]
fn DeviceList(session: Signal<Option<Session>>, active: Session) -> Element {
    let view = use_context::<Signal<View>>();
    let mut view = view;
    let client = client_for(&active);
    let devices = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_devices().await }
    });
    expire_session_on_auth_error(session, devices);

    rsx! {
        h2 { "Devices" }
        match &*devices.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No devices yet." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Hostname" }
                            th { "Site" }
                            th { "Approved" }
                            th { "Connected" }
                        }
                    }
                    tbody {
                        for device in list.iter() {
                            tr {
                                key: "{device.id}",
                                td {
                                    a {
                                        href: "#",
                                        onclick: {
                                            let id = device.id.clone();
                                            move |event: MouseEvent| {
                                                event.prevent_default();
                                                view.set(View::DeviceDetail(id.clone()));
                                            }
                                        },
                                        "{device.name}"
                                    }
                                }
                                td { {device.hostname.clone().unwrap_or_default()} }
                                td { {device.site.clone().unwrap_or_default()} }
                                td { {yes_no(device.is_approved)} }
                                td { {yes_no(device.is_connected)} }
                            }
                        }
                    }
                }
            },
        }
    }
}

/// Detail view of one device, with an approval action while the device
/// is not approved yet.
#[component]
fn DeviceDetail(session: Signal<Option<Session>>, active: Session, id: String) -> Element {
    let view = use_context::<Signal<View>>();
    let mut view = view;
    let mut message = use_signal(|| Option::<String>::None);
    let client = client_for(&active);
    let fetch_id = id.clone();
    let mut device_resource = use_resource(move || {
        let mut client = client.clone();
        let id = fetch_id.clone();
        async move { client.get_device(&id).await }
    });
    expire_session_on_auth_error(session, device_resource);

    let approve = {
        let active = active.clone();
        let id = id.clone();
        move |_| {
            let mut client = client_for(&active);
            let id = id.clone();
            message.set(None);
            spawn(async move {
                match client.approve_device(&id).await {
                    Ok(_) => device_resource.restart(),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        h2 { "Device detail" }
        button { onclick: move |_| view.set(View::Devices), "Back to devices" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        match &*device_resource.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(device)) => rsx! {
                table {
                    tbody {
                        tr { th { "Name" } td { "{device.name}" } }
                        tr { th { "ID" } td { "{device.id}" } }
                        tr { th { "Description" } td { {device.description.clone().unwrap_or_default()} } }
                        tr { th { "Hostname" } td { {device.hostname.clone().unwrap_or_default()} } }
                        tr { th { "Site" } td { {device.site.clone().unwrap_or_default()} } }
                        tr { th { "Organization" } td { {device.org.clone().unwrap_or_default()} } }
                        tr { th { "Approved" } td { {yes_no(device.is_approved)} } }
                        tr { th { "Connected" } td { {yes_no(device.is_connected)} } }
                    }
                }
                if device.is_approved != Some(true) {
                    button { onclick: approve, "Approve device" }
                }
            },
        }
    }
}

/// Organization list with creation and default-organization selection.
///
/// Selecting an organization matters beyond this screen: the backend
/// resolves devices, tokens and members through the user's default
/// organization and fails those endpoints while none is set.
#[component]
fn OrganizationList(session: Signal<Option<Session>>, active: Session) -> Element {
    let mut name = use_signal(String::new);
    let mut group = use_signal(String::new);
    let mut message = use_signal(|| Option::<String>::None);
    let client = client_for(&active);
    let mut organizations = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_organizations().await }
    });
    expire_session_on_auth_error(session, organizations);

    let create = {
        let active = active.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let org_name = name.read().clone();
            let org_group = group.read().clone();
            let stored = active.clone();
            message.set(None);
            spawn(async move {
                match client.create_organization(&org_name, &org_group).await {
                    Ok(_) => {
                        persist_rotated_session(session, &client, &stored);
                        organizations.restart();
                    }
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        h2 { "Organizations" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        match &*organizations.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No organizations yet." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Description" }
                            th { "Group" }
                            th {}
                        }
                    }
                    tbody {
                        for org in list.iter() {
                            tr {
                                key: "{org.id}",
                                td { "{org.name}" }
                                td { {org.description.clone().unwrap_or_default()} }
                                td { {org.group.clone().unwrap_or_default()} }
                                td {
                                    button {
                                        onclick: {
                                            let active = active.clone();
                                            let org_id = org.id.clone();
                                            move |_| {
                                                let mut client = client_for(&active);
                                                let org_id = org_id.clone();
                                                let stored = active.clone();
                                                message.set(None);
                                                spawn(async move {
                                                    match client.select_organization(&org_id).await {
                                                        Ok(_) => {
                                                            persist_rotated_session(session, &client, &stored);
                                                            organizations.restart();
                                                        }
                                                        Err(problem) => {
                                                            message.set(Some(problem.to_string()))
                                                        }
                                                    }
                                                });
                                            }
                                        },
                                        "Set as default"
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        form { class: "card", onsubmit: create,
            h3 { "Create organization" }
            label { "Name"
                input {
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            label { "Group (name)"
                input {
                    value: "{group}",
                    oninput: move |event| group.set(event.value()),
                }
            }
            button { r#type: "submit", "Create" }
        }
    }
}

/// Registration token list with a creation form; secret values in the
/// list are masked, while a freshly created token is shown in full once
/// (it is the credential devices register with).
#[component]
fn TokenList(session: Signal<Option<Session>>, active: Session) -> Element {
    let mut name = use_signal(String::new);
    let mut org = use_signal(String::new);
    let mut message = use_signal(|| Option::<String>::None);
    let mut created = use_signal(|| Option::<crate::models::Token>::None);
    let client = client_for(&active);
    let mut tokens = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_tokens().await }
    });
    expire_session_on_auth_error(session, tokens);

    let create = {
        let active = active.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let token_name = name.read().clone();
            let token_org = org.read().clone();
            message.set(None);
            spawn(async move {
                match client.create_token(&token_name, &token_org).await {
                    Ok(token) => {
                        created.set(Some(token));
                        tokens.restart();
                    }
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        h2 { "Tokens" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        if let Some(token) = created.read().clone() {
            p { "Created token {token.name}: {token.token} (shown once; store it safely)" }
        }
        match &*tokens.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No tokens yet." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Token" }
                            th { "Organization" }
                            th { "Created" }
                        }
                    }
                    tbody {
                        for token in list.iter() {
                            tr {
                                key: "{token.id}",
                                td { "{token.name}" }
                                td { {mask_secret(&token.token)} }
                                td { {token.org.clone().unwrap_or_default()} }
                                td { {token.created_at.clone().unwrap_or_default()} }
                            }
                        }
                    }
                }
            },
        }
        form { class: "card", onsubmit: create,
            h3 { "Create token" }
            label { "Name"
                input {
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            label { "Organization ID"
                input {
                    value: "{org}",
                    oninput: move |event| org.set(event.value()),
                }
            }
            button { r#type: "submit", "Create" }
        }
    }
}

/// Member list with an invitation form: users and their role within
/// the account, a group or an organization.
#[component]
fn MemberList(session: Signal<Option<Session>>, active: Session) -> Element {
    let mut email = use_signal(String::new);
    let mut first_name = use_signal(String::new);
    let mut last_name = use_signal(String::new);
    let mut job_title = use_signal(String::new);
    let mut scope = use_signal(|| "organization".to_string());
    let mut role = use_signal(|| "viewer".to_string());
    let mut entity = use_signal(String::new);
    let mut message = use_signal(|| Option::<String>::None);
    let mut invited = use_signal(|| Option::<String>::None);
    let client = client_for(&active);
    let mut members = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_members().await }
    });
    expire_session_on_auth_error(session, members);

    let invite = {
        let active = active.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let request = crate::models::InviteMemberRequest {
                email: email.read().clone(),
                user_first_name: first_name.read().clone(),
                user_last_name: last_name.read().clone(),
                user_job_title: job_title.read().clone(),
                user_permission_to: scope.read().clone(),
                user_role: role.read().clone(),
                user_entity: entity.read().clone(),
            };
            message.set(None);
            spawn(async move {
                match client.invite_member(&request).await {
                    Ok(response) => {
                        invited.set(Some(format!(
                            "{} ({}) — {}",
                            response.name, response.email, response.status
                        )));
                        members.restart();
                    }
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        h2 { "Members" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        if let Some(text) = invited.read().clone() {
            p { "Invited: {text}" }
        }
        match &*members.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No members visible." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "E-mail" }
                            th { "Scope" }
                            th { "Group / Organization" }
                            th { "Role" }
                        }
                    }
                    tbody {
                        for member in list.iter() {
                            tr {
                                key: "{member.id}",
                                td { {member.user_name.clone().unwrap_or_default()} }
                                td { {member.user_email.clone().unwrap_or_default()} }
                                td { {member.to.clone().unwrap_or_default()} }
                                td {
                                    {
                                        member
                                            .organization_name
                                            .clone()
                                            .filter(|name| !name.is_empty())
                                            .or_else(|| member.group.clone())
                                            .unwrap_or_default()
                                    }
                                }
                                td { {member.role.clone().unwrap_or_default()} }
                            }
                        }
                    }
                }
            },
        }
        form { class: "card", onsubmit: invite,
            h3 { "Invite member" }
            label { "E-mail"
                input {
                    value: "{email}",
                    oninput: move |event| email.set(event.value()),
                }
            }
            label { "First name"
                input {
                    value: "{first_name}",
                    oninput: move |event| first_name.set(event.value()),
                }
            }
            label { "Last name"
                input {
                    value: "{last_name}",
                    oninput: move |event| last_name.set(event.value()),
                }
            }
            label { "Job title"
                input {
                    value: "{job_title}",
                    oninput: move |event| job_title.set(event.value()),
                }
            }
            label { "Scope"
                select {
                    value: "{scope}",
                    onchange: move |event| scope.set(event.value()),
                    option { value: "account", "Account" }
                    option { value: "group", "Group" }
                    option { value: "organization", "Organization" }
                }
            }
            label { "Role"
                select {
                    value: "{role}",
                    onchange: move |event| role.set(event.value()),
                    option { value: "owner", "Owner (account scope only)" }
                    option { value: "manager", "Manager" }
                    option { value: "viewer", "Viewer" }
                }
            }
            label { "Entity (account/organization ID, or group name)"
                input {
                    value: "{entity}",
                    oninput: move |event| entity.set(event.value()),
                }
            }
            button { r#type: "submit", "Invite" }
        }
    }
}

/// Tunnel list: the active tunnels of the default organization, with
/// both endpoint devices named.
#[component]
fn TunnelList(session: Signal<Option<Session>>, active: Session) -> Element {
    let client = client_for(&active);
    let tunnels = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_tunnels().await }
    });
    expire_session_on_auth_error(session, tunnels);

    rsx! {
        h2 { "Tunnels" }
        match &*tunnels.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No active tunnels." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Number" }
                            th { "Device A" }
                            th { "Device B" }
                            th { "Encryption" }
                            th { "Active" }
                        }
                    }
                    tbody {
                        for tunnel in list.iter() {
                            tr {
                                key: "{tunnel.id}",
                                td { {tunnel.num.map(|num| num.to_string()).unwrap_or_default()} }
                                td {
                                    {
                                        tunnel
                                            .device_a
                                            .as_ref()
                                            .and_then(|device| device.name.clone())
                                            .unwrap_or_default()
                                    }
                                }
                                td {
                                    {
                                        tunnel
                                            .device_b
                                            .as_ref()
                                            .and_then(|device| device.name.clone())
                                            .unwrap_or_default()
                                    }
                                }
                                td { {tunnel.encryption_method.clone().unwrap_or_default()} }
                                td { {yes_no(tunnel.is_active)} }
                            }
                        }
                    }
                }
            },
        }
    }
}

/// Renders an optional boolean as user-facing text.
fn yes_no(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "-",
    }
}

/// Minimal styling for the reference UI.
const APP_CSS: &str = r#"
body { font-family: system-ui, sans-serif; margin: 2rem; }
.page { max-width: 60rem; margin: 0 auto; }
.card { display: flex; flex-direction: column; gap: 0.75rem; max-width: 24rem; }
.card label { display: flex; flex-direction: column; gap: 0.25rem; }
.bar { display: flex; gap: 0.75rem; align-items: center; margin-bottom: 1rem; }
.nav.active { font-weight: bold; }
.error { color: #b00020; }
table { border-collapse: collapse; }
th, td { border: 1px solid #ccc; padding: 0.35rem 0.6rem; text-align: left; }
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yes_no_covers_all_cases() {
        assert_eq!(yes_no(Some(true)), "yes");
        assert_eq!(yes_no(Some(false)), "no");
        assert_eq!(yes_no(None), "-");
    }
}
