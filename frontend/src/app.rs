// SPDX-License-Identifier: Apache-2.0
//! Dioxus components for the reflexion frontend.
//!
//! The screens cover the management surface of the official
//! backend's OpenAPI:
//!
//! - login, registration and e-mail verification,
//! - an organization summary (dashboard counters) and the three
//!   management dashboards (network connectivity, world map,
//!   traffic PPS/BPS — see [`crate::dashboard`]),
//! - the device list, a device detail view with configuration,
//!   status, health, statistics and static routes, device approval,
//!   configuration apply and deletion,
//! - organization listing, creation, default-organization selection
//!   and deletion,
//! - registration token listing, creation and deletion,
//! - the member list, member invitation and member removal,
//! - the tunnel list,
//! - accounts and account selection, API access tokens,
//! - notifications and per-organization notification settings,
//! - path labels, IPsec peers, device jobs, invoices,
//! - policy collections (path selection, firewall, QoS,
//!   application identifications), VRRP groups and the app store,
//!   each with a per-field editor (see [`crate::editor`]) over the
//!   loosely-typed documents, plus the raw-JSON fallback view.
//!
//! Navigation is a simple in-memory view state rather than a router:
//! the slice is a reference client for checking backend compatibility, and
//! deep links are not a requirement yet.

use crate::dashboard::{self, ChartArea, TrafficPoint};
use crate::editor::{self, Collection, FieldKind, FieldSpec, PathSeg, WriteMode};
use crate::session::{default_store, Session};
use dioxus::prelude::*;
use reflexion_api_client::{
    AccessTokenRequest, AccountSelectRequest, ApiError, Client, DeviceCommand, DeviceRequest,
    EdgeLoopback, LoginRequest, MemberRequest, NotificationsIDPutRequest, OrganizationRequest,
    OrganizationSelectRequest, PathLabelRequest, RegisterRequest, StaticRouteRequest, Token,
    TokenRequest, VerifyAccountRequest,
};
use serde_json::Value;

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
    /// Organization summary dashboard.
    Summary,
    /// Network connectivity dashboard.
    Connectivity,
    /// World map dashboard.
    WorldMap,
    /// Traffic PPS/BPS dashboard.
    Traffic,
    /// Account list.
    Accounts,
    /// API access token list.
    AccessTokens,
    /// Notification list.
    Notifications,
    /// Notification settings for the selected organization.
    NotificationSettings,
    /// Path label list.
    PathLabels,
    /// A loosely-typed collection screen (peers, jobs, policies, ...).
    DocList(DocKind),
}

/// Builds an authenticated client for a stored session.
///
/// Development builds accept the backend's self-signed localhost
/// certificate; this matches how the official backend is run locally.
fn client_for(session: &Session) -> Client {
    let mut client = Client::with_options(session.base_url.clone(), true);
    client.set_token(session.token.clone());
    client
}

/// Persists the session after an operation that may have rotated the
/// JWT (organization creation or selection).
///
/// The stored session keeps its base URL and user name; only the token
/// is replaced with the client's current one.
fn persist_rotated_session(session: Signal<Option<Session>>, client: &Client, current: &Session) {
    let mut session = session;
    if let Some(token) = client.token() {
        if token != current.token {
            let updated = Session {
                base_url: current.base_url.clone(),
                token: token.to_string(),
                user_name: current.user_name.clone(),
                org_id: current.org_id.clone(),
            };
            default_store().save(&updated);
            session.set(Some(updated));
        }
    }
}

/// Persists the session after an organization was created or
/// selected as the default: remembers the organization id (needed by
/// the notification endpoints) in addition to any rotated JWT.
fn persist_org_selection(
    session: Signal<Option<Session>>,
    client: &Client,
    current: &Session,
    org_id: &str,
) {
    let mut session = session;
    let token = client
        .token()
        .map(str::to_string)
        .unwrap_or_else(|| current.token.clone());
    let updated = Session {
        base_url: current.base_url.clone(),
        token,
        user_name: current.user_name.clone(),
        org_id: Some(org_id.to_string()),
    };
    if updated != *current {
        default_store().save(&updated);
        session.set(Some(updated));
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
        match session.read().clone() {
            Some(active) => rsx! { Shell { session, active } },
            None => rsx! {
                div { class: "auth-page",
                    div { class: "auth-card",
                        h1 { class: "brand", "reflexion" }
                        LoginScreen { session }
                    }
                }
            },
        }
    }
}

/// Captcha policy learned from `GET /api/public/config`.
///
/// Until the policy is known the challenge is treated as enforced,
/// mirroring the fork backend's own React client.
#[derive(Clone, Copy, PartialEq, Eq)]
struct CaptchaPolicy {
    /// The public configuration has been fetched (or the fetch failed;
    /// a failed fetch means "not enforced", for the official backend,
    /// which has no such endpoint).
    ready: bool,
    /// The backend requires a captcha token.
    enforced: bool,
}

/// JavaScript driving the Cloudflare Turnstile widget: loads the
/// Turnstile API once, renders the widget into `#turnstile-container`
/// and forwards every token (or an empty string on expiry/error) to
/// Rust through the eval channel. The site key arrives over the same
/// channel.
const TURNSTILE_JS: &str = r#"
const sitekey = await dioxus.recv();
if (!window.__reflexionTsLoad) {
    window.__reflexionTsLoad = new Promise((resolve, reject) => {
        const script = document.createElement('script');
        script.src = 'https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit';
        script.async = true;
        script.onload = () => resolve();
        script.onerror = () => reject(new Error('turnstile failed to load'));
        document.head.appendChild(script);
    });
}
await window.__reflexionTsLoad;
const el = document.getElementById('turnstile-container');
if (el && window.turnstile) {
    if (window.__reflexionTsWidget !== undefined) {
        try { window.turnstile.remove(window.__reflexionTsWidget); } catch (e) {}
        window.__reflexionTsWidget = undefined;
    }
    el.innerHTML = '';
    window.__reflexionTsWidget = window.turnstile.render(el, {
        sitekey: sitekey,
        callback: t => dioxus.send(t),
        'expired-callback': () => dioxus.send(''),
        'error-callback': () => dioxus.send(''),
    });
}
"#;

/// Cloudflare Turnstile challenge for the login and registration
/// forms. Fetches the captcha policy from the backend's public
/// configuration; when the backend enforces a captcha, renders the
/// widget and keeps the current token in `token`. Changing
/// `reset_key` re-renders the widget (tokens are single-use, so a
/// failed attempt needs a fresh one). When the public configuration
/// cannot be fetched — the official backend has no such endpoint —
/// the captcha is treated as not enforced.
#[component]
fn TurnstileChallenge(
    base_url: Signal<String>,
    policy: Signal<CaptchaPolicy>,
    token: Signal<String>,
    reset_key: Signal<u32>,
) -> Element {
    let mut policy = policy;
    let mut token = token;
    use_effect(move || {
        let generation = *reset_key.read();
        let target = base_url.read().clone();
        spawn(async move {
            let mut client = Client::with_options(target, true);
            let config = client.public_config().await.ok();
            let enforced = config.as_ref().is_some_and(|cfg| {
                cfg.captcha_enforced
                    .unwrap_or(cfg.captcha_site_key.is_some())
            });
            let site_key = config
                .as_ref()
                .and_then(|cfg| cfg.captcha_site_key.clone())
                .filter(|key| !key.is_empty());
            policy.set(CaptchaPolicy {
                ready: true,
                enforced,
            });
            if !enforced {
                return;
            }
            let Some(site_key) = site_key else {
                return;
            };
            token.set(String::new());
            let mut eval = document::eval(TURNSTILE_JS);
            if eval.send(site_key).is_err() {
                return;
            }
            while let Ok(value) = eval.recv::<String>().await {
                if *reset_key.read() != generation {
                    break;
                }
                token.set(value);
            }
        });
    });
    rsx! {
        div { id: "turnstile-container" }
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
    let mut show_register = use_signal(|| false);
    let captcha_policy = use_signal(|| CaptchaPolicy {
        ready: false,
        enforced: true,
    });
    let captcha_token = use_signal(String::new);
    let mut captcha_reset = use_signal(|| 0_u32);

    if *show_register.read() {
        return rsx! { RegisterScreen { base_url, show_register } };
    }

    let onsubmit = move |event: FormEvent| {
        event.prevent_default();
        if *busy.read() {
            return;
        }
        busy.set(true);
        error.set(None);
        let credentials = (username.read().clone(), password.read().clone());
        let target = base_url.read().clone();
        let captcha = {
            let token = captcha_token.read().clone();
            if token.is_empty() {
                None
            } else {
                Some(token)
            }
        };
        spawn(async move {
            let mut client = Client::with_options(target.clone(), true);
            match client
                .login(&LoginRequest {
                    username: credentials.0,
                    password: credentials.1,
                    captcha,
                })
                .await
            {
                Ok(response) => {
                    let stored = Session {
                        base_url: target,
                        token: client.token().unwrap_or_default().to_string(),
                        user_name: response.name,
                        org_id: None,
                    };
                    default_store().save(&stored);
                    session.set(Some(stored));
                }
                Err(problem) => {
                    error.set(Some(problem.to_string()));
                    // The captcha token was consumed by the attempt;
                    // render a fresh widget for the next one.
                    let next = *captcha_reset.read() + 1;
                    captcha_reset.set(next);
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
            TurnstileChallenge {
                base_url,
                policy: captcha_policy,
                token: captcha_token,
                reset_key: captcha_reset,
            }
            if let Some(message) = error.read().clone() {
                p { class: "error", "{message}" }
            }
            button {
                r#type: "submit",
                disabled: *busy.read() || !captcha_policy.read().ready
                    || (captcha_policy.read().enforced && captcha_token.read().is_empty()),
                if *busy.read() { "Logging in..." } else { "Log in" }
            }
            p {
                a {
                    href: "#",
                    onclick: move |event: MouseEvent| {
                        event.prevent_default();
                        show_register.set(true);
                    },
                    "Create account"
                }
            }
        }
    }
}

/// Authenticated shell: a sidebar with the navigation grouped after
/// the official flexiWAN UI (Home, Account, Users, Inventory,
/// Traffic Optimization, Security, High-Availability, App Store,
/// Troubleshoot), the signed-in user with the logout action at the
/// bottom, and the current view in the content area. The official
/// About group has no screen in this client, so it is omitted
/// rather than shown empty.
#[component]
fn Shell(session: Signal<Option<Session>>, active: Session) -> Element {
    let view = use_context_provider(|| Signal::new(View::Devices));
    let mut session = session;

    let logout = move |_| {
        default_store().clear();
        session.set(None);
    };

    rsx! {
        div { class: "shell",
            aside { class: "sidebar",
                div { class: "sidebar-brand", "reflexion" }
                nav { class: "sidebar-nav",
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Home" }
                        NavButton { view, target: View::Summary, label: "Summary" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Dashboards" }
                        NavButton { view, target: View::Connectivity, label: "Network connectivity" }
                        NavButton { view, target: View::WorldMap, label: "World map" }
                        NavButton { view, target: View::Traffic, label: "Traffic PPS/BPS" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Account" }
                        NavButton { view, target: View::Accounts, label: "Accounts" }
                        NavButton { view, target: View::AccessTokens, label: "Access tokens" }
                        NavButton { view, target: View::NotificationSettings, label: "Notification settings" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Users" }
                        NavButton { view, target: View::Members, label: "Members" }
                        NavButton { view, target: View::Tokens, label: "Tokens" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Inventory" }
                        NavButton { view, target: View::Devices, label: "Devices" }
                        NavButton { view, target: View::Organizations, label: "Organizations" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Traffic Optimization" }
                        NavButton { view, target: View::Tunnels, label: "Tunnels" }
                        NavButton { view, target: View::PathLabels, label: "Path labels" }
                        NavButton { view, target: View::DocList(DocKind::QosPolicies), label: "QoS" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Security" }
                        NavButton { view, target: View::DocList(DocKind::FirewallPolicies), label: "Firewall" }
                        NavButton { view, target: View::DocList(DocKind::MlPolicies), label: "Path policies" }
                        NavButton { view, target: View::DocList(DocKind::AppIdentifications), label: "App IDs" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "High-Availability" }
                        NavButton { view, target: View::DocList(DocKind::Vrrp), label: "VRRP" }
                        NavButton { view, target: View::DocList(DocKind::Peers), label: "Peers" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "App Store" }
                        NavButton { view, target: View::DocList(DocKind::AppStore), label: "App store" }
                        NavButton { view, target: View::DocList(DocKind::PurchasedApps), label: "Installed apps" }
                    }
                    div { class: "nav-group",
                        h3 { class: "nav-group-title", "Troubleshoot" }
                        NavButton { view, target: View::DocList(DocKind::Jobs), label: "Jobs" }
                        NavButton { view, target: View::Notifications, label: "Notifications" }
                        NavButton { view, target: View::DocList(DocKind::Invoices), label: "Invoices" }
                    }
                }
                div { class: "sidebar-user",
                    span { class: "user-name", "{active.user_name}" }
                    span { class: "user-url", "{active.base_url}" }
                    button { onclick: logout, "Log out" }
                }
            }
            main { class: "content",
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
                View::Summary => rsx! { SummaryScreen { session, active: active.clone() } },
                View::Connectivity => rsx! {
                    ConnectivityScreen { session, active: active.clone() }
                },
                View::WorldMap => rsx! { WorldMapScreen { session, active: active.clone() } },
                View::Traffic => rsx! { TrafficScreen { session, active: active.clone() } },
                View::Accounts => rsx! { AccountList { session, active: active.clone() } },
                View::AccessTokens => rsx! {
                    AccessTokenScreen { session, active: active.clone() }
                },
                View::Notifications => rsx! {
                    NotificationList { session, active: active.clone() }
                },
                View::NotificationSettings => rsx! {
                    NotificationSettings { session, active: active.clone() }
                },
                View::PathLabels => rsx! { PathLabelScreen { session, active: active.clone() } },
                View::DocList(kind) => rsx! {
                    DocListScreen { session, active: active.clone(), kind }
                },
            }
            }
        }
    }
}

/// One navigation button; highlighted when its view is active. The
/// device detail view counts as part of the device list, so the
/// sidebar keeps the Devices entry highlighted there.
#[component]
fn NavButton(view: Signal<View>, target: View, label: &'static str) -> Element {
    let mut view = view;
    let is_active = {
        let current = view.read();
        *current == target
            || (target == View::Devices && matches!(&*current, View::DeviceDetail(_)))
    };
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
        async move { client.get_device(&id, None).await }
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
                match client
                    .update_device(
                        &id,
                        &DeviceRequest {
                            is_approved: Some(true),
                            ..Default::default()
                        },
                        None,
                        None,
                    )
                    .await
                {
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
                DeviceSections { session, active: active.clone(), id: device.id.clone() }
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
        async move { client.list_organizations(None, None).await }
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
                match client
                    .create_organization(&OrganizationRequest {
                        name: org_name,
                        description: None,
                        group: org_group,
                        encryption_method: None,
                        vxlan_port: None,
                        tunnel_range: None,
                    })
                    .await
                {
                    Ok(created) => {
                        persist_org_selection(session, &client, &stored, &created.id);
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
                                    button { class: "danger",
                                        onclick: {
                                            let active = active.clone();
                                            let org_id = org.id.clone();
                                            move |_| {
                                                let mut client = client_for(&active);
                                                let org_id = org_id.clone();
                                                message.set(None);
                                                spawn(async move {
                                                    match client.delete_organization(&org_id).await {
                                                        Ok(()) => organizations.restart(),
                                                        Err(problem) => {
                                                            message.set(Some(problem.to_string()))
                                                        }
                                                    }
                                                });
                                            }
                                        },
                                        "Delete"
                                    }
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
                                                    match client.select_organization(&OrganizationSelectRequest { org: org_id.clone() }).await {
                                                        Ok(_) => {
                                                            persist_org_selection(session, &client, &stored, &org_id);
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
    let mut created = use_signal(|| Option::<Token>::None);
    let client = client_for(&active);
    let mut tokens = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_tokens(None, None, None, None).await }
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
                match client
                    .create_token(
                        &TokenRequest {
                            name: Some(token_name),
                            description: None,
                            server: None,
                            org: Some(token_org),
                        },
                        None,
                    )
                    .await
                {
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
            p { {format!("Created token {}: {} (shown once; store it safely)", token.name.clone().unwrap_or_default(), token.token.clone().unwrap_or_default())} }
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
                            th {}
                        }
                    }
                    tbody {
                        for token in list.iter() {
                            tr {
                                key: "{token.id.clone().unwrap_or_default()}",
                                td { {token.name.clone().unwrap_or_default()} }
                                td { {mask_secret(token.token.as_deref().unwrap_or_default())} }
                                td { {token.org.clone().unwrap_or_default()} }
                                td { {token.created_at.clone().unwrap_or_default()} }
                                td {
                                    button { class: "danger",
                                        onclick: {
                                            let active = active.clone();
                                            let token_id = token.id.clone().unwrap_or_default();
                                            move |_| {
                                                let mut client = client_for(&active);
                                                let token_id = token_id.clone();
                                                message.set(None);
                                                spawn(async move {
                                                    match client.delete_token(&token_id, None).await {
                                                        Ok(()) => tokens.restart(),
                                                        Err(problem) => {
                                                            message.set(Some(problem.to_string()))
                                                        }
                                                    }
                                                });
                                            }
                                        },
                                        "Delete"
                                    }
                                }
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
        async move { client.list_members(None, None, None, None, None).await }
    });
    expire_session_on_auth_error(session, members);

    let invite = {
        let active = active.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let request = MemberRequest {
                email: Some(email.read().clone()),
                user_id: None,
                user_first_name: Some(first_name.read().clone()),
                user_last_name: Some(last_name.read().clone()),
                user_job_title: Some(job_title.read().clone()),
                user_permission_to: Some(scope.read().clone()),
                user_role: Some(role.read().clone()),
                user_entity: Some(entity.read().clone()),
            };
            message.set(None);
            spawn(async move {
                match client.create_member(&request).await {
                    Ok(response) => {
                        invited.set(Some(format!(
                            "{} ({})",
                            response
                                .user_name
                                .clone()
                                .unwrap_or_else(|| request.email.clone().unwrap_or_default()),
                            response
                                .user_email
                                .clone()
                                .unwrap_or_else(|| request.email.clone().unwrap_or_default())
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
                            th {}
                        }
                    }
                    tbody {
                        for member in list.iter() {
                            tr {
                                key: "{member.id.clone().unwrap_or_default()}",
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
                                td {
                                    button { class: "danger",
                                        onclick: {
                                            let active = active.clone();
                                            let member_id = member.id.clone().unwrap_or_default();
                                            move |_| {
                                                let mut client = client_for(&active);
                                                let member_id = member_id.clone();
                                                message.set(None);
                                                spawn(async move {
                                                    match client.delete_member(&member_id).await {
                                                        Ok(()) => members.restart(),
                                                        Err(problem) => {
                                                            message.set(Some(problem.to_string()))
                                                        }
                                                    }
                                                });
                                            }
                                        },
                                        "Remove"
                                    }
                                }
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
        async move {
            client
                .list_tunnels(None, None, None, None, None, None, None)
                .await
        }
    });
    expire_session_on_auth_error(session, tunnels);

    rsx! {
        h2 { "Tunnels" }
        TunnelCreateForm { session, active: active.clone() }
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
                            th { "Status" }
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
                                            .and_then(|device| device.get("name")).and_then(Value::as_str).map(str::to_string)
                                            .unwrap_or_default()
                                    }
                                }
                                td {
                                    {
                                        tunnel
                                            .device_b
                                            .as_ref()
                                            .and_then(|device| device.get("name")).and_then(Value::as_str).map(str::to_string)
                                            .unwrap_or_default()
                                    }
                                }
                                td { {tunnel.tunnel_status.clone().unwrap_or_default()} }
                                td { {yes_no(tunnel.is_active)} }
                            }
                        }
                    }
                }
            },
        }
    }
}

/// Minimal tunnel creation (finding F8): one device to a
/// peer, or two devices site-to-site, through the fork's
/// `POST /api/devices/apply` `tunnels` method. Path-label
/// selection and hub-and-spoke stay API-only for now.
#[component]
fn TunnelCreateForm(session: Signal<Option<Session>>, active: Session) -> Element {
    let client = client_for(&active);
    let devices = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_devices().await }
    });
    expire_session_on_auth_error(session, devices);
    let client = client_for(&active);
    let peers = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_peers(None, None, None).await }
    });
    expire_session_on_auth_error(session, peers);
    let mut device_a = use_signal(String::new);
    let mut target_kind = use_signal(|| "peer".to_string());
    let mut target = use_signal(String::new);
    let mut encryption = use_signal(|| "none".to_string());
    let mut routing = use_signal(|| "static".to_string());
    let mut message = use_signal(|| Option::<String>::None);

    let create = {
        let active = active.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let (a, kind, target, encryption, routing) =
                (device_a(), target_kind(), target(), encryption(), routing());
            if a.is_empty() || target.is_empty() {
                message.set(Some("Select a device and a target.".to_string()));
                return;
            }
            let (devices, meta) = if kind == "peer" {
                (
                    serde_json::json!({ "ids": [a] }),
                    serde_json::json!({
                        "tunnelType": "peer",
                        "peers": [target],
                        "pathLabels": [],
                        "encryptionMethod": encryption,
                        "advancedOptions": { "routing": routing },
                    }),
                )
            } else {
                (
                    serde_json::json!({ "ids": [a, target] }),
                    serde_json::json!({
                        "topology": "fullMesh",
                        "pathLabels": [],
                        "encryptionMethod": encryption,
                        "advancedOptions": { "routing": routing },
                    }),
                )
            };
            let command = DeviceCommand {
                method: Some("tunnels".to_string()),
                devices: Some(devices),
                meta: Some(meta),
            };
            message.set(None);
            spawn(async move {
                match client.apply_devices(&command, None).await {
                    Ok(result) => message.set(Some(format!(
                        "Tunnel creation {} ({} job(s)). Reload to see the list.",
                        result.status.unwrap_or_default(),
                        result.ids.len()
                    ))),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    let device_options: Vec<(String, String)> = match &*devices.read() {
        Some(Ok(list)) => list
            .iter()
            .map(|device| (device.id.clone(), device.name.clone()))
            .collect(),
        _ => Vec::new(),
    };
    let peer_options: Vec<(String, String)> = match &*peers.read() {
        Some(Ok(list)) => list
            .iter()
            .filter_map(|peer| {
                peer.id
                    .clone()
                    .map(|id| (id, peer.name.clone().unwrap_or_default()))
            })
            .collect(),
        _ => Vec::new(),
    };
    let target_options = if target_kind() == "peer" {
        peer_options
    } else {
        device_options.clone()
    };

    rsx! {
        form { onsubmit: create,
            h3 { "Create tunnel" }
            label { "Device"
                select {
                    value: "{device_a}",
                    onchange: move |event| device_a.set(event.value()),
                    option { value: "", "Select device" }
                    for (id, name) in device_options.iter() {
                        option { key: "{id}", value: "{id}", "{name}" }
                    }
                }
            }
            label { "Target type"
                select {
                    value: "{target_kind}",
                    onchange: move |event| {
                        target_kind.set(event.value());
                        target.set(String::new());
                    },
                    option { value: "peer", "Peer" }
                    option { value: "device", "Device (site-to-site)" }
                }
            }
            label { "Target"
                select {
                    value: "{target}",
                    onchange: move |event| target.set(event.value()),
                    option { value: "", "Select target" }
                    for (id, name) in target_options.iter() {
                        option { key: "{id}", value: "{id}", "{name}" }
                    }
                }
            }
            label { "Encryption"
                select {
                    value: "{encryption}",
                    onchange: move |event| encryption.set(event.value()),
                    option { value: "none", "None (VXLAN)" }
                    option { value: "psk", "PSK (GRE + IPsec)" }
                    option { value: "ikev2", "IKEv2" }
                }
            }
            label { "Routing"
                select {
                    value: "{routing}",
                    onchange: move |event| routing.set(event.value()),
                    option { value: "static", "Static" }
                    option { value: "ospf", "OSPF" }
                    option { value: "bgp", "BGP" }
                }
            }
            button { r#type: "submit", "Create" }
            if let Some(text) = message() {
                p { "{text}" }
            }
        }
    }
}

/// Base URL used when the user does not configure another backend.
const DEFAULT_BASE_URL: &str = "https://localhost:3443";

/// Extracts a display string from a loosely-typed API document.
///
/// Several collections (policies, peers, jobs, store entries) have
/// large nested schemas; the reference UI lists them by their most
/// identifying fields instead of modelling every property. The first
/// non-empty of `keys` wins.
fn doc_str<'a>(doc: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| doc.get(key)?.as_str())
}

/// Best-effort title for a loosely-typed API document: its `name`,
/// then `title`, then its `_id`.
fn doc_title(doc: &Value) -> String {
    doc_str(doc, &["name", "title"])
        .or_else(|| doc_str(doc, &["_id"]))
        .unwrap_or("(unnamed)")
        .to_string()
}

/// The `_id` of a loosely-typed API document, if present. Most
/// collections use string ids; jobs carry an integer `_id` in the
/// golden master, so numbers are rendered too.
fn doc_id(doc: &Value) -> Option<String> {
    match doc.get("_id")? {
        Value::String(id) => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

/// Masks a secret for display, keeping only a short prefix.
///
/// Tokens longer than eight characters are shown as their first eight
/// characters followed by an ellipsis marker; shorter values are fully
/// masked. The result never reveals more than the first eight characters.
fn mask_secret(secret: &str) -> String {
    if secret.chars().count() > 8 {
        let prefix: String = secret.chars().take(8).collect();
        format!("{prefix}…")
    } else {
        "*".repeat(secret.chars().count().max(1))
    }
}

/// Renders one counter section of the organization summary
/// (`{connected: 1, total: 3}`) as `1 connected / 3 total`.
///
/// The api-client crate carries the summary's counter sections as
/// untyped JSON (the golden master declares them as plain objects
/// with no properties), so the counters are read out of the document
/// here; a missing section or counter renders as 0.
fn summary_line(section: &Option<Value>, keys: &[&str]) -> String {
    keys.iter()
        .map(|key| {
            let count = section
                .as_ref()
                .and_then(|doc| doc.get(key))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            format!("{count} {key}")
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Renders an optional boolean as user-facing text.
fn yes_no(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "-",
    }
}

/// The application stylesheet (`assets/main.css`).
///
/// The sheet is compiled into the binary rather than served as a
/// separate asset: the `asset!` pipeline would make the styles depend
/// on the Dioxus CLI's asset handling, while the reference client is
/// also bundled by hand (cargo + wasm-bindgen) and run inside the
/// desktop WebView. An inlined `<style>` element behaves identically
/// on both targets and needs no network access.
const APP_CSS: &str = include_str!("../assets/main.css");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yes_no_covers_all_cases() {
        assert_eq!(yes_no(Some(true)), "yes");
        assert_eq!(yes_no(Some(false)), "no");
        assert_eq!(yes_no(None), "-");
    }

    #[test]
    fn mask_secret_hides_the_tail() {
        assert_eq!(mask_secret("0123456789abcdef"), "01234567…");
        assert_eq!(mask_secret("short"), "*****");
        assert_eq!(mask_secret(""), "*");
    }

    #[test]
    fn doc_helpers_pick_identifying_fields() {
        let doc = serde_json::json!({ "_id": "id1", "title": "Hello", "status": "ok" });
        assert_eq!(doc_title(&doc), "Hello");
        assert_eq!(doc_id(&doc), Some("id1".to_string()));
        assert_eq!(doc_str(&doc, &["missing", "status"]), Some("ok"));
        let bare = serde_json::json!({ "_id": "id2" });
        assert_eq!(doc_title(&bare), "id2");
    }

    #[test]
    fn with_gateway6_preserves_the_raw_interface_document() {
        let interfaces = serde_json::json!([
            {"devId": "pci:0000:00:08.00", "type": "WAN", "locked": true,
             "addr6": "2001:db8::2/64", "customField": {"keep": [1, 2]}},
            {"devId": "pci:0000:00:09.00", "type": "LAN"},
        ]);
        let next = with_gateway6(&interfaces, "pci:0000:00:08.00", " fe80::1 ");
        assert_eq!(next[0]["gateway6"], "fe80::1");
        assert_eq!(next[0]["customField"], serde_json::json!({"keep": [1, 2]}));
        assert_eq!(next[0]["locked"], true);
        assert!(next[1].get("gateway6").is_none());
        // Empty clears the key; unknown devId is a no-op.
        let cleared = with_gateway6(&next, "pci:0000:00:08.00", "");
        assert!(cleared[0].get("gateway6").is_none());
        assert_eq!(
            with_gateway6(&interfaces, "pci:0000:00:0a.00", "fe80::1"),
            interfaces
        );
    }

    #[test]
    fn metric_input_parsing_and_raw_edit() {
        assert_eq!(parse_metric_input(""), Ok(None));
        assert_eq!(parse_metric_input(" 0 "), Ok(Some(0)));
        assert_eq!(parse_metric_input("1999999999"), Ok(Some(1999999999)));
        for bad in ["-1", "2000000000", "abc", "1.5"] {
            assert!(parse_metric_input(bad).is_err(), "{bad}");
        }
        let interfaces = serde_json::json!([
            {"devId": "wan1", "type": "WAN", "customField": {"keep": [1]}},
            {"devId": "lan1", "type": "LAN"},
        ]);
        let next = with_metric(&interfaces, "wan1", Some(200));
        assert_eq!(next[0]["metric"], 200);
        assert_eq!(next[0]["customField"], serde_json::json!({"keep": [1]}));
        assert!(next[1].get("metric").is_none());
        let cleared = with_metric(&next, "wan1", None);
        assert!(cleared[0].get("metric").is_none());
        assert_eq!(with_metric(&interfaces, "missing", Some(1)), interfaces);
    }

    #[test]
    fn summary_line_reads_counters_from_untyped_sections() {
        let section = Some(serde_json::json!({ "connected": 1, "total": 3 }));
        assert_eq!(
            summary_line(&section, &["connected", "approved", "total"]),
            "1 connected / 0 approved / 3 total"
        );
        assert_eq!(summary_line(&None, &["connected"]), "0 connected");
    }
}

/// Pretty-printed JSON rendering for loosely-typed API documents.
#[component]
fn JsonView(value: Value) -> Element {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
    rsx! { pre { class: "json", "{text}" } }
}

/// The loosely-typed collections that share one list screen.
///
/// Policies, peers, jobs and store entries have large nested schemas;
/// they are listed by name and edited through the per-field editors
/// in [`crate::editor`] (fields from the golden master), with the
/// raw document still available on demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DocKind {
    /// IPsec peers (`/api/peers`).
    Peers,
    /// Device jobs (`/api/jobs`).
    Jobs,
    /// Path selection (multi-link) policies (`/api/mlpolicies`).
    MlPolicies,
    /// Firewall policies (`/api/firewallpolicies`).
    FirewallPolicies,
    /// QoS policies (`/api/qosPolicies`).
    QosPolicies,
    /// Application identifications (`/api/appidentifications`).
    AppIdentifications,
    /// VRRP groups (`/api/vrrp`).
    Vrrp,
    /// App store catalog (`/api/appstore`).
    AppStore,
    /// Purchased / installed applications (`/api/appstore/purchased`).
    PurchasedApps,
    /// Billing invoices (`/api/invoices`).
    Invoices,
}

impl DocKind {
    /// Screen title.
    fn title(self) -> &'static str {
        match self {
            DocKind::Peers => "Peers (IPsec)",
            DocKind::Jobs => "Device jobs",
            DocKind::MlPolicies => "Path selection policies",
            DocKind::FirewallPolicies => "Firewall policies",
            DocKind::QosPolicies => "QoS policies",
            DocKind::AppIdentifications => "Application identifications",
            DocKind::Vrrp => "VRRP groups",
            DocKind::AppStore => "App store",
            DocKind::PurchasedApps => "Installed applications",
            DocKind::Invoices => "Invoices",
        }
    }

    /// The editor collection modelling this screen's documents.
    fn collection(self) -> Collection {
        match self {
            DocKind::Peers => Collection::Peers,
            DocKind::Jobs => Collection::Jobs,
            DocKind::MlPolicies => Collection::MlPolicies,
            DocKind::FirewallPolicies => Collection::FirewallPolicies,
            DocKind::QosPolicies => Collection::QosPolicies,
            DocKind::AppIdentifications => Collection::AppIdentifications,
            DocKind::Vrrp => Collection::Vrrp,
            DocKind::AppStore => Collection::AppStore,
            DocKind::PurchasedApps => Collection::PurchasedApps,
            DocKind::Invoices => Collection::Invoices,
        }
    }

    /// List endpoint (full `/api/...` path).
    fn path(self) -> &'static str {
        self.collection().path()
    }

    /// Whether entries can be deleted (`DELETE {path}/{id}`).
    fn deletable(self) -> bool {
        !matches!(self, DocKind::AppStore | DocKind::Invoices)
    }
}

/// One document open in the editor: its backend id (`None` while
/// creating) and the document as fetched (the editor clones it into
/// its draft, so unmodelled fields survive the edit).
#[derive(Clone, PartialEq)]
struct Editing {
    id: Option<String>,
    doc: Value,
}

/// Generic list screen for the [`DocKind`] collections: title, a
/// per-field editor for the selected document (FE-02; read-only
/// detail where the API has no write endpoint), the raw-JSON detail
/// toggle, creation where the API supports it, purchase on the app
/// store catalog, and deletion where the API supports it.
#[component]
fn DocListScreen(session: Signal<Option<Session>>, active: Session, kind: DocKind) -> Element {
    let mut message = use_signal(|| Option::<String>::None);
    let mut selected = use_signal(|| Option::<Value>::None);
    let mut editing = use_signal(|| Option::<Editing>::None);
    let client = client_for(&active);
    let mut docs = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_values(kind.path()).await }
    });
    expire_session_on_auth_error(session, docs);
    let collection = kind.collection();
    let creatable = collection.write_mode() == WriteMode::CreateUpdate;

    rsx! {
        h2 { "{kind.title()}" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        if creatable {
            div { class: "bar",
                button {
                    onclick: move |_| {
                        editing.set(Some(Editing {
                            id: None,
                            doc: Value::Object(Default::default()),
                        }));
                    },
                    "Create"
                }
            }
        }
        match &*docs.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "Nothing here yet." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Detail" }
                            th { "Status" }
                            th {}
                        }
                    }
                    tbody {
                        for doc in list.iter() {
                            tr {
                                key: "{doc_title(doc)}",
                                td { "{doc_title(doc)}" }
                                td { {doc_str(doc, &["description", "type", "to"]).unwrap_or_default().to_string()} }
                                td { {doc_str(doc, &["status", "state"]).unwrap_or_default().to_string()} }
                                td {
                                    button {
                                        onclick: {
                                            let doc = doc.clone();
                                            move |_| {
                                                editing.set(Some(Editing {
                                                    id: doc_id(&doc),
                                                    doc: doc.clone(),
                                                }));
                                            }
                                        },
                                        if collection.write_mode() == WriteMode::ReadOnly { "View" } else { "Edit" }
                                    }
                                    button {
                                        onclick: {
                                            let doc = doc.clone();
                                            move |_| selected.set(Some(doc.clone()))
                                        },
                                        "JSON"
                                    }
                                    if kind == DocKind::AppStore {
                                        if let Some(id) = doc_id(doc) {
                                            button {
                                                onclick: {
                                                    let active = active.clone();
                                                    let id = id.clone();
                                                    move |_| {
                                                        let mut client = client_for(&active);
                                                        let id = id.clone();
                                                        message.set(None);
                                                        spawn(async move {
                                                            match client.purchase_application(&id).await {
                                                                Ok(_) => message.set(Some(
                                                                    "Purchased; see Installed applications."
                                                                        .to_string(),
                                                                )),
                                                                Err(problem) => {
                                                                    message.set(Some(problem.to_string()))
                                                                }
                                                            }
                                                        });
                                                    }
                                                },
                                                "Purchase"
                                            }
                                        }
                                    }
                                    if kind.deletable() {
                                        if let Some(id) = doc_id(doc) {
                                            button { class: "danger",
                                                onclick: {
                                                    let active = active.clone();
                                                    let id = id.clone();
                                                    move |_| {
                                                        let mut client = client_for(&active);
                                                        let path = format!("{}/{}", kind.path(), id);
                                                        message.set(None);
                                                        spawn(async move {
                                                            match client.delete_value(&path).await {
                                                                Ok(()) => docs.restart(),
                                                                Err(problem) => {
                                                                    message.set(Some(problem.to_string()))
                                                                }
                                                            }
                                                        });
                                                    }
                                                },
                                                "Delete"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        if let Some(open) = editing.read().clone() {
            DocEditor {
                active: active.clone(),
                kind,
                editing: open,
                on_close: move |_| editing.set(None),
                on_saved: move |_| {
                    editing.set(None);
                    docs.restart();
                },
            }
        }
        if let Some(doc) = selected.read().clone() {
            JsonView { value: doc }
        }
    }
}

/// Per-field editor for one loosely-typed document (FE-02).
///
/// The draft is a clone of the fetched document; controls mutate
/// only the paths they model, so unmodelled fields are preserved
/// verbatim on save. The raw-JSON view stays available as an
/// advanced fallback (applying it replaces the draft). Saving goes
/// through the api-client's untyped write helpers with the target
/// computed by [`editor::write_target`]; backend errors are shown
/// as-is.
#[component]
fn DocEditor(
    active: Session,
    kind: DocKind,
    editing: Editing,
    on_close: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let collection = kind.collection();
    let draft = use_signal(|| editing.doc.clone());
    let mut raw_mode = use_signal(|| false);
    let mut raw_text = use_signal(String::new);
    let mut message = use_signal(|| Option::<String>::None);
    let read_only = collection.write_mode() == WriteMode::ReadOnly;
    let heading = match &editing.id {
        Some(_) if read_only => format!("{} detail", kind.title()),
        Some(_) => format!("Edit {}", doc_title(&editing.doc)),
        None => format!("Create {}", kind.title()),
    };

    let save = {
        let active = active.clone();
        let id = editing.id.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let Some(target) = editor::write_target(collection, &draft.read(), id.as_deref())
            else {
                return;
            };
            let mut client = client_for(&active);
            message.set(None);
            spawn(async move {
                let result = if target.create {
                    client.create_value(&target.path, &target.body).await
                } else {
                    client.update_value(&target.path, &target.body).await
                };
                match result {
                    Ok(_) => on_saved.call(()),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        form { class: "card editor", onsubmit: save,
            h3 { "{heading}" }
            if let Some(text) = message.read().clone() {
                p { class: "error", "{text}" }
            }
            div { class: "bar",
                button {
                    r#type: "button",
                    onclick: move |_| {
                        if *raw_mode.read() {
                            raw_mode.set(false);
                        } else {
                            raw_text.set(
                                serde_json::to_string_pretty(&*draft.read())
                                    .unwrap_or_default(),
                            );
                            raw_mode.set(true);
                        }
                    },
                    if *raw_mode.read() { "Field editor" } else { "Raw JSON" }
                }
                button {
                    r#type: "button",
                    onclick: move |_| on_close.call(()),
                    "Close"
                }
            }
            if *raw_mode.read() {
                label { "Document (JSON)"
                    textarea {
                        class: "json-editor",
                        rows: "24",
                        value: "{raw_text}",
                        readonly: read_only,
                        oninput: move |event| raw_text.set(event.value()),
                    }
                }
                if !read_only {
                    button {
                        r#type: "button",
                        onclick: {
                            let mut draft = draft;
                            move |_| {
                                match serde_json::from_str::<Value>(&raw_text.read()) {
                                    Ok(value) if value.is_object() => {
                                        draft.set(value);
                                        message.set(None);
                                        raw_mode.set(false);
                                    }
                                    Ok(_) => message.set(Some(
                                        "The document must be a JSON object.".to_string(),
                                    )),
                                    Err(problem) => {
                                        message.set(Some(format!("Invalid JSON: {problem}")))
                                    }
                                }
                            }
                        },
                        "Apply JSON to the form"
                    }
                }
            } else {
                for spec in collection.fields() {
                    FieldEditor {
                        spec: *spec,
                        draft,
                        path: vec![PathSeg::key(spec.key)],
                        read_only: read_only
                            || !collection.field_editable(&editing.doc, spec.key),
                    }
                }
            }
            if !read_only {
                button { r#type: "submit", "Save" }
            }
        }
    }
}

/// One modelled field's control, bound to `path` in the draft.
/// Object and object-list fields recurse; scalar controls commit on
/// change (text on input), and unparseable input leaves the draft
/// untouched (the control simply keeps showing the draft's value).
#[component]
fn FieldEditor(
    spec: FieldSpec,
    draft: Signal<Value>,
    path: Vec<PathSeg>,
    read_only: bool,
) -> Element {
    let mut draft = draft;
    let label = if spec.required {
        format!("{} *", spec.label)
    } else {
        spec.label.to_string()
    };
    let value = editor::get_path(&draft.read(), &path).cloned();
    match spec.kind {
        FieldKind::Object(fields) => rsx! {
            fieldset { class: "editor-group",
                legend { "{label}" }
                for field in fields {
                    FieldEditor {
                        spec: *field,
                        draft,
                        path: {
                            let mut nested = path.clone();
                            nested.push(PathSeg::key(field.key));
                            nested
                        },
                        read_only,
                    }
                }
            }
        },
        FieldKind::ObjectList(fields) => {
            let rows = value
                .as_ref()
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            rsx! {
                fieldset { class: "editor-group",
                    legend { "{label}" }
                    for index in 0..rows {
                        fieldset { class: "editor-row",
                            legend { "{spec.label} {index + 1}" }
                            for field in fields {
                                FieldEditor {
                                    spec: *field,
                                    draft,
                                    path: {
                                        let mut nested = path.clone();
                                        nested.push(PathSeg::Index(index));
                                        nested.push(PathSeg::key(field.key));
                                        nested
                                    },
                                    read_only,
                                }
                            }
                            if !read_only {
                                button {
                                    r#type: "button",
                                    class: "danger",
                                    onclick: {
                                        let path = path.clone();
                                        move |_| {
                                            editor::remove_row(&mut draft.write(), &path, index);
                                        }
                                    },
                                    "Remove"
                                }
                            }
                        }
                    }
                    if !read_only {
                        button {
                            r#type: "button",
                            onclick: {
                                let path = path.clone();
                                move |_| editor::add_row(&mut draft.write(), &path)
                            },
                            "Add {spec.label}"
                        }
                    }
                }
            }
        }
        FieldKind::Bool => {
            let current = editor::field_text(value.as_ref(), spec.kind);
            rsx! {
                label { "{label}"
                    select {
                        value: "{current}",
                        disabled: read_only,
                        onchange: {
                            let path = path.clone();
                            move |event: FormEvent| {
                                let _ = editor::set_field(
                                    &mut draft.write(),
                                    &path,
                                    spec.kind,
                                    &event.value(),
                                );
                            }
                        },
                        option { value: "", "(unset)" }
                        option { value: "true", "true" }
                        option { value: "false", "false" }
                    }
                }
            }
        }
        FieldKind::Enum(values) => {
            let current = editor::field_text(value.as_ref(), spec.kind);
            // A current value outside the spec enum stays selectable
            // so opening the editor never silently rewrites it.
            let extra = (!current.is_empty() && !values.contains(&current.as_str()))
                .then(|| current.clone());
            rsx! {
                label { "{label}"
                    select {
                        value: "{current}",
                        disabled: read_only,
                        onchange: {
                            let path = path.clone();
                            move |event: FormEvent| {
                                let _ = editor::set_field(
                                    &mut draft.write(),
                                    &path,
                                    spec.kind,
                                    &event.value(),
                                );
                            }
                        },
                        option { value: "", "(unset)" }
                        for option_value in values {
                            option { value: "{option_value}", "{option_value}" }
                        }
                        if let Some(extra) = extra {
                            option { value: "{extra}", "{extra} (current)" }
                        }
                    }
                }
            }
        }
        FieldKind::StringList if editor::string_list_editable(value.as_ref()) => {
            let current = editor::field_text(value.as_ref(), spec.kind);
            rsx! {
                label { "{label}"
                    textarea {
                        rows: "3",
                        value: "{current}",
                        readonly: read_only,
                        onchange: {
                            let path = path.clone();
                            move |event: FormEvent| {
                                let _ = editor::set_field(
                                    &mut draft.write(),
                                    &path,
                                    spec.kind,
                                    &event.value(),
                                );
                            }
                        },
                    }
                }
            }
        }
        FieldKind::Json | FieldKind::StringList => {
            // Free-form subtree (or a string list whose stored shape
            // is not an array of strings): JSON text, committed on
            // change; invalid JSON leaves the draft untouched.
            let current = editor::field_text(value.as_ref(), FieldKind::Json);
            rsx! {
                label { "{label}"
                    textarea {
                        class: "json-editor",
                        rows: "6",
                        value: "{current}",
                        readonly: read_only,
                        onchange: {
                            let path = path.clone();
                            move |event: FormEvent| {
                                let _ = editor::set_field(
                                    &mut draft.write(),
                                    &path,
                                    FieldKind::Json,
                                    &event.value(),
                                );
                            }
                        },
                    }
                }
            }
        }
        FieldKind::Text | FieldKind::Number => {
            let current = editor::field_text(value.as_ref(), spec.kind);
            rsx! {
                label { "{label}"
                    input {
                        value: "{current}",
                        readonly: read_only,
                        onchange: {
                            let path = path.clone();
                            move |event: FormEvent| {
                                let _ = editor::set_field(
                                    &mut draft.write(),
                                    &path,
                                    spec.kind,
                                    &event.value(),
                                );
                            }
                        },
                    }
                }
            }
        }
    }
}

/// Dashboard: organization summary counters.
#[component]
fn SummaryScreen(session: Signal<Option<Session>>, active: Session) -> Element {
    let client = client_for(&active);
    let summary = use_resource(move || {
        let mut client = client.clone();
        async move { client.get_organization_summary(None).await }
    });
    expire_session_on_auth_error(session, summary);

    rsx! {
        h2 { "Summary" }
        match &*summary.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(summary)) => rsx! {
                table {
                    tbody {
                        tr {
                            th { "Devices" }
                            td { {summary_line(&summary.devices, &["connected", "approved", "running", "total"])} }
                        }
                        tr {
                            th { "Tunnels" }
                            td { {summary_line(&summary.tunnels, &["connected", "notConnected", "pending", "unknown", "total"])} }
                        }
                    }
                }
            },
        }
    }
}

/// Dashboard: network connectivity — every device with its
/// approval/connection state and link-monitor internet access
/// (when reported), plus the tunnels between devices.
///
/// Data sources are the existing reads only: the device
/// documents (`GET /api/devices`, untyped so the per-interface
/// `internetAccess` values and the mirrored healing state are
/// visible) and the tunnel list. Healing state rides in the
/// agents' statistics entries; the backend retains it in the
/// stored conversion and mirrors the latest onto the device
/// document (patch 90), which is what this screen reads.
#[component]
fn ConnectivityScreen(session: Signal<Option<Session>>, active: Session) -> Element {
    let view = use_context::<Signal<View>>();
    let mut view = view;
    let client = client_for(&active);
    let data = use_resource(move || {
        let mut client = client.clone();
        async move {
            let devices = client.list_values("/api/devices").await?;
            let tunnels = client
                .list_tunnels(None, None, None, None, None, None, None)
                .await?;
            Ok::<_, ApiError>((devices, tunnels))
        }
    });
    expire_session_on_auth_error(session, data);

    rsx! {
        h2 { "Network connectivity" }
        match &*data.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok((devices, tunnels))) => {
                let connected = devices
                    .iter()
                    .filter(|device| {
                        device.get("isConnected").and_then(Value::as_bool) == Some(true)
                    })
                    .count();
                let active_tunnels = tunnels
                    .iter()
                    .filter(|tunnel| tunnel.is_active == Some(true))
                    .count();
                rsx! {
                    p {
                        "{connected} of {devices.len()} devices connected; "
                        "{active_tunnels} of {tunnels.len()} tunnels active."
                    }
                    h3 { "Devices" }
                    if devices.is_empty() {
                        p { "No devices yet." }
                    } else {
                        table {
                            thead {
                                tr {
                                    th { "Name" }
                                    th { "Site" }
                                    th { "Approved" }
                                    th { "Connected" }
                                    th { "Internet access" }
                                    th { "Healing" }
                                }
                            }
                            tbody {
                                for device in devices.iter() {
                                    tr {
                                        key: "{doc_id(device).unwrap_or_default()}",
                                        td {
                                            if let Some(id) = doc_id(device) {
                                                a {
                                                    href: "#",
                                                    onclick: move |event: MouseEvent| {
                                                        event.prevent_default();
                                                        view.set(View::DeviceDetail(id.clone()));
                                                    },
                                                    {doc_title(device)}
                                                }
                                            } else {
                                                {doc_title(device)}
                                            }
                                        }
                                        td { {doc_str(device, &["site"]).unwrap_or_default()} }
                                        td {
                                            {yes_no(
                                                device.get("isApproved").and_then(Value::as_bool),
                                            )}
                                        }
                                        td {
                                            {yes_no(
                                                device.get("isConnected").and_then(Value::as_bool),
                                            )}
                                        }
                                        td {
                                            {match dashboard::internet_access(device) {
                                                Some(true) => "yes",
                                                Some(false) => "no",
                                                None => "unknown",
                                            }}
                                        }
                                        td {
                                            {dashboard::healing_summary(device)
                                                .unwrap_or_else(|| "unknown".to_string())}
                                        }
                                    }
                                }
                            }
                        }
                        p { class: "note",
                            "Internet access is the link monitor's report; "
                            "\"unknown\" means no interface has reported it."
                        }
                    }
                    h3 { "Tunnels" }
                    if tunnels.is_empty() {
                        p { "No tunnels." }
                    } else {
                        table {
                            thead {
                                tr {
                                    th { "Number" }
                                    th { "Device A" }
                                    th { "Device B" }
                                    th { "Status" }
                                    th { "Active" }
                                }
                            }
                            tbody {
                                for tunnel in tunnels.iter() {
                                    tr {
                                        key: "{tunnel.id}",
                                        td {
                                            {tunnel
                                                .num
                                                .map(|num| num.to_string())
                                                .unwrap_or_default()}
                                        }
                                        td { {dashboard::endpoint_name(tunnel.device_a.as_ref())} }
                                        td { {dashboard::endpoint_name(tunnel.device_b.as_ref())} }
                                        td { {tunnel.tunnel_status.clone().unwrap_or_default()} }
                                        td { {yes_no(tunnel.is_active)} }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Dashboard: world map — devices plotted by their stored
/// `coords` (`[latitude, longitude]`) on a self-contained
/// equirectangular coordinate plot (graticule + markers; no
/// tile service, no bundled coastline). Devices without valid
/// coordinates are listed below the plot, never omitted.
#[component]
fn WorldMapScreen(session: Signal<Option<Session>>, active: Session) -> Element {
    let client = client_for(&active);
    let devices = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_devices().await }
    });
    expire_session_on_auth_error(session, devices);

    // Graticule every 30 degrees; equator and prime meridian
    // are drawn stronger.
    let mut graticule: Vec<(f64, f64, f64, f64, bool)> = Vec::new();
    for longitude in (-150..=150).step_by(30) {
        let (x, _) = dashboard::project(0.0, longitude as f64, 720.0, 360.0);
        graticule.push((x, 0.0, x, 360.0, longitude == 0));
    }
    for latitude in (-60..=60).step_by(30) {
        let (_, y) = dashboard::project(latitude as f64, 0.0, 720.0, 360.0);
        graticule.push((0.0, y, 720.0, y, latitude == 0));
    }

    rsx! {
        h2 { "World map" }
        match &*devices.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) => {
                let plotted: Vec<_> = list
                    .iter()
                    .filter_map(|device| {
                        dashboard::valid_coords(device.coords.as_deref())
                            .map(|coords| (device, coords))
                    })
                    .collect();
                let unplotted: Vec<_> = list
                    .iter()
                    .filter(|device| {
                        dashboard::valid_coords(device.coords.as_deref()).is_none()
                    })
                    .collect();
                rsx! {
                    p { class: "note",
                        "Coordinate plot (equirectangular): longitude across, "
                        "latitude down, graticule every 30 degrees. No map "
                        "tiles or coastline data are loaded."
                    }
                    svg {
                        class: "world-map",
                        view_box: "0 0 720 360",
                        role: "img",
                        rect { class: "map-bg", x: "0", y: "0", width: "720", height: "360" }
                        for (x1, y1, x2, y2, strong) in graticule.iter() {
                            line {
                                class: if *strong { "graticule strong" } else { "graticule" },
                                x1: "{x1:.1}",
                                y1: "{y1:.1}",
                                x2: "{x2:.1}",
                                y2: "{y2:.1}",
                            }
                        }
                        for (device, (latitude, longitude)) in plotted.iter() {
                            {
                                let (x, y) =
                                    dashboard::project(*latitude, *longitude, 720.0, 360.0);
                                rsx! {
                                    circle {
                                        key: "{device.id}",
                                        class: if device.is_connected == Some(true) {
                                            "marker connected"
                                        } else {
                                            "marker"
                                        },
                                        cx: "{x:.1}",
                                        cy: "{y:.1}",
                                        r: "5",
                                        title {
                                            "{device.name} ({latitude:.2}, {longitude:.2})"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    p {
                        "{plotted.len()} of {list.len()} devices plotted "
                        "(filled markers are connected)."
                    }
                    if !unplotted.is_empty() {
                        h3 { "Devices without coordinates" }
                        table {
                            thead {
                                tr {
                                    th { "Name" }
                                    th { "Site" }
                                    th { "Connected" }
                                }
                            }
                            tbody {
                                for device in unplotted.iter() {
                                    tr {
                                        key: "{device.id}",
                                        td { "{device.name}" }
                                        td { {device.site.clone().unwrap_or_default()} }
                                        td { {yes_no(device.is_connected)} }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One traffic chart: inline SVG with two rate lines (receive
/// and transmit), gridlines and formatted axis labels. All
/// scaling is [`crate::dashboard`] pure logic.
#[component]
fn TrafficChart(title: &'static str, points: Vec<TrafficPoint>, packets: bool) -> Element {
    let area = ChartArea {
        width: 720.0,
        height: 240.0,
        pad_left: 72.0,
        pad_right: 12.0,
        pad_top: 12.0,
        pad_bottom: 28.0,
    };
    let peak = points
        .iter()
        .map(|point| point.rx.max(point.tx))
        .fold(0.0_f64, f64::max);
    let y_max = dashboard::nice_max(peak);
    let ticks = dashboard::axis_ticks(y_max, 4);
    let format = if packets {
        dashboard::format_packet_rate
    } else {
        dashboard::format_byte_rate
    };
    let rx_line = dashboard::polyline_points(&points, true, &area, y_max);
    let tx_line = dashboard::polyline_points(&points, false, &area, y_max);
    let latest = points.last().copied();
    let time_labels: Vec<(f64, String)> = if points.is_empty() {
        Vec::new()
    } else {
        let first = points.first().unwrap();
        let middle = &points[points.len() / 2];
        let last = points.last().unwrap();
        vec![
            (area.left(), dashboard::format_time_hhmm(first.time)),
            (
                (area.left() + area.right()) / 2.0,
                dashboard::format_time_hhmm(middle.time),
            ),
            (area.right(), dashboard::format_time_hhmm(last.time)),
        ]
    };

    rsx! {
        h3 { "{title}" }
        if points.is_empty() {
            p { "No statistics samples yet." }
        } else {
            svg {
                class: "chart",
                view_box: "0 0 720 240",
                role: "img",
                for tick in ticks.iter() {
                    line {
                        class: "gridline",
                        x1: "{area.left():.1}",
                        y1: "{area.y(*tick, y_max):.1}",
                        x2: "{area.right():.1}",
                        y2: "{area.y(*tick, y_max):.1}",
                    }
                    text {
                        class: "axis-label",
                        x: "{area.left() - 6.0:.1}",
                        y: "{area.y(*tick, y_max) + 4.0:.1}",
                        text_anchor: "end",
                        {format(*tick)}
                    }
                }
                polyline { class: "chart-line rx", points: "{rx_line}" }
                polyline { class: "chart-line tx", points: "{tx_line}" }
                for (x, label) in time_labels.iter() {
                    text {
                        class: "axis-label",
                        x: "{x:.1}",
                        y: "{area.height - 8.0:.1}",
                        text_anchor: "middle",
                        "{label}"
                    }
                }
            }
            if let Some(latest) = latest {
                p { class: "note",
                    span { class: "legend rx", "Receive" }
                    " {format(latest.rx)} · "
                    span { class: "legend tx", "Transmit" }
                    " {format(latest.tx)} (latest sample, UTC times)"
                }
            }
        }
    }
}

/// Dashboard: traffic PPS/BPS — aggregate receive/transmit
/// rates across all devices, from each device's stored
/// statistics series (`GET /api/devices/{id}/statistics`, the
/// backend's per-interface rate aggregation). Byte rates are
/// labelled B/s: the backend's `rx_bps`/`tx_bps` are bytes per
/// second despite the name.
#[component]
fn TrafficScreen(session: Signal<Option<Session>>, active: Session) -> Element {
    let client = client_for(&active);
    let data = use_resource(move || {
        let mut client = client.clone();
        async move {
            let devices = client.list_devices().await?;
            let mut byte_series: Vec<Vec<TrafficPoint>> = Vec::new();
            let mut packet_series: Vec<Vec<TrafficPoint>> = Vec::new();
            let mut tunnel_byte_series: Vec<Vec<TrafficPoint>> = Vec::new();
            let mut tunnel_packet_series: Vec<Vec<TrafficPoint>> = Vec::new();
            let mut failed = 0usize;
            for device in &devices {
                match client
                    .get_device_statistics(&device.id, None, None, None, None)
                    .await
                {
                    Ok(rows) => {
                        byte_series.push(
                            rows.iter()
                                .filter_map(|row| {
                                    Some(TrafficPoint {
                                        time: row.time?,
                                        rx: row.rx_bps.unwrap_or(0.0),
                                        tx: row.tx_bps.unwrap_or(0.0),
                                    })
                                })
                                .collect(),
                        );
                        packet_series.push(
                            rows.iter()
                                .filter_map(|row| {
                                    Some(TrafficPoint {
                                        time: row.time?,
                                        rx: row.rx_pps.unwrap_or(0.0),
                                        tx: row.tx_pps.unwrap_or(0.0),
                                    })
                                })
                                .collect(),
                        );
                    }
                    Err(_) => failed += 1,
                }
                // Tunnel rates (F7): the per-device
                // tunnel-statistics aggregation, summed
                // the same way. Rows are untyped (the
                // golden master's TunnelStatistics schema
                // declares no properties).
                if let Ok(rows) = client
                    .get_device_tunnel_statistics(&device.id, None, None, None, None)
                    .await
                {
                    let point = |row: &Value, rx_key: &str, tx_key: &str| {
                        Some(TrafficPoint {
                            time: row.get("time")?.as_i64()?,
                            rx: row.get(rx_key).and_then(Value::as_f64).unwrap_or(0.0),
                            tx: row.get(tx_key).and_then(Value::as_f64).unwrap_or(0.0),
                        })
                    };
                    tunnel_byte_series.push(
                        rows.iter()
                            .filter_map(|row| point(row, "rx_bps", "tx_bps"))
                            .collect(),
                    );
                    tunnel_packet_series.push(
                        rows.iter()
                            .filter_map(|row| point(row, "rx_pps", "tx_pps"))
                            .collect(),
                    );
                }
            }
            Ok::<_, ApiError>((
                dashboard::downsample(&dashboard::aggregate_series(&byte_series), 120),
                dashboard::downsample(&dashboard::aggregate_series(&packet_series), 120),
                dashboard::downsample(&dashboard::aggregate_series(&tunnel_byte_series), 120),
                dashboard::downsample(&dashboard::aggregate_series(&tunnel_packet_series), 120),
                devices.len(),
                failed,
            ))
        }
    });
    expire_session_on_auth_error(session, data);

    rsx! {
        h2 { "Traffic PPS/BPS" }
        match &*data.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok((bytes, packets, tunnel_bytes, tunnel_packets, device_count, failed))) => rsx! {
                p {
                    "Aggregate across {device_count} devices"
                    if *failed > 0 {
                        " ({failed} devices' statistics could not be read)"
                    }
                    "."
                }
                TrafficChart { title: "Bytes per second", points: bytes.clone(), packets: false }
                TrafficChart { title: "Packets per second", points: packets.clone(), packets: true }
                TrafficChart { title: "Tunnel bytes per second", points: tunnel_bytes.clone(), packets: false }
                TrafficChart { title: "Tunnel packets per second", points: tunnel_packets.clone(), packets: true }
            },
        }
    }
}

/// Account list with account selection (switches the active account
/// and rotates the JWT, like organization selection).
#[component]
fn AccountList(session: Signal<Option<Session>>, active: Session) -> Element {
    let mut message = use_signal(|| Option::<String>::None);
    let client = client_for(&active);
    let mut accounts = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_accounts(None, None).await }
    });
    expire_session_on_auth_error(session, accounts);

    rsx! {
        h2 { "Accounts" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        match &*accounts.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No accounts." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "ID" }
                            th { "MFA forced" }
                            th {}
                        }
                    }
                    tbody {
                        for account in list.iter() {
                            tr {
                                key: "{account.id.clone().unwrap_or_default()}",
                                td { {account.name.clone().unwrap_or_default()} }
                                td { {account.id.clone().unwrap_or_default()} }
                                td { {yes_no(account.force_mfa)} }
                                td {
                                    button {
                                        onclick: {
                                            let active = active.clone();
                                            let account_id = account.id.clone().unwrap_or_default();
                                            move |_| {
                                                let mut client = client_for(&active);
                                                let account_id = account_id.clone();
                                                let stored = active.clone();
                                                message.set(None);
                                                spawn(async move {
                                                    match client.select_account(&AccountSelectRequest { account: account_id }).await {
                                                        Ok(_) => {
                                                            persist_rotated_session(session, &client, &stored);
                                                            accounts.restart();
                                                        }
                                                        Err(problem) => {
                                                            message.set(Some(problem.to_string()))
                                                        }
                                                    }
                                                });
                                            }
                                        },
                                        "Select"
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
    }
}

/// API access tokens: list, create (the key is shown once) and delete.
///
/// Creation uses the same permission triple as member invitations:
/// a scope (`account` / `group` / `organization`), a role and the
/// scoped entity (account id, group name or organization id).
#[component]
fn AccessTokenScreen(session: Signal<Option<Session>>, active: Session) -> Element {
    let mut name = use_signal(String::new);
    let mut scope = use_signal(|| "account".to_string());
    let mut role = use_signal(|| "owner".to_string());
    let mut entity = use_signal(String::new);
    let mut message = use_signal(|| Option::<String>::None);
    let mut created_key = use_signal(|| Option::<String>::None);
    let client = client_for(&active);
    let mut keys = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_values("/api/accesstokens").await }
    });
    expire_session_on_auth_error(session, keys);

    let create = {
        let active = active.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let (n, s, r, e) = (
                name.read().clone(),
                scope.read().clone(),
                role.read().clone(),
                entity.read().clone(),
            );
            message.set(None);
            spawn(async move {
                match client
                    .create_access_token(
                        &AccessTokenRequest {
                            name: Some(n),
                            access_key_permission_to: s,
                            access_key_role: r,
                            access_key_entity: e,
                            validity_entity: None,
                        },
                        None,
                    )
                    .await
                {
                    Ok(created) => {
                        created_key.set(created.token);
                        keys.restart();
                    }
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        h2 { "Access tokens (API keys)" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        if let Some(key) = created_key.read().clone() {
            p { "Created access key: {key} (shown once; store it safely)" }
        }
        match &*keys.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No access tokens yet." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Scope" }
                            th { "Role" }
                            th { "Valid" }
                            th {}
                        }
                    }
                    tbody {
                        for doc in list.iter() {
                            tr {
                                key: "{doc_title(doc)}",
                                td { "{doc_title(doc)}" }
                                td { {doc_str(doc, &["to"]).unwrap_or_default().to_string()} }
                                td { {doc_str(doc, &["role"]).unwrap_or_default().to_string()} }
                                td { {doc.get("isValid").and_then(Value::as_bool).map(|v| if v { "yes" } else { "no" }).unwrap_or_default().to_string()} }
                                td {
                                    if let Some(id) = doc_id(doc) {
                                        button { class: "danger",
                                            onclick: {
                                                let active = active.clone();
                                                let id = id.clone();
                                                move |_| {
                                                    let mut client = client_for(&active);
                                                    let path = format!("/api/accesstokens/{id}");
                                                    message.set(None);
                                                    spawn(async move {
                                                        match client.delete_value(&path).await {
                                                            Ok(()) => keys.restart(),
                                                            Err(problem) => {
                                                                message.set(Some(problem.to_string()))
                                                            }
                                                        }
                                                    });
                                                }
                                            },
                                            "Delete"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        form { class: "card", onsubmit: create,
            h3 { "Create access token" }
            label { "Name"
                input {
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            label { "Scope"
                select {
                    value: "{scope}",
                    oninput: move |event| scope.set(event.value()),
                    option { value: "account", "account" }
                    option { value: "group", "group" }
                    option { value: "organization", "organization" }
                }
            }
            label { "Role"
                select {
                    value: "{role}",
                    oninput: move |event| role.set(event.value()),
                    option { value: "owner", "owner" }
                    option { value: "manager", "manager" }
                    option { value: "viewer", "viewer" }
                }
            }
            label { "Entity (account id, group name or organization id)"
                input {
                    value: "{entity}",
                    oninput: move |event| entity.set(event.value()),
                }
            }
            button { r#type: "submit", "Create" }
        }
    }
}

/// Notification list with a resolve action. Resolving needs the
/// organization id as an explicit parameter, taken from the session's
/// selected organization.
#[component]
fn NotificationList(session: Signal<Option<Session>>, active: Session) -> Element {
    let mut message = use_signal(|| Option::<String>::None);
    let client = client_for(&active);
    let mut notifications = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_values("/api/notifications").await }
    });
    expire_session_on_auth_error(session, notifications);
    let org_id = active.org_id.clone();

    rsx! {
        h2 { "Notifications" }
        if org_id.is_none() {
            p { "Select an organization first (Organizations screen) to resolve notifications." }
        }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        match &*notifications.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No notifications." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Time" }
                            th { "Title" }
                            th { "Severity" }
                            th { "Status" }
                            th {}
                        }
                    }
                    tbody {
                        for doc in list.iter() {
                            tr {
                                key: "{doc_title(doc)}",
                                td { {doc_str(doc, &["time", "createdAt"]).unwrap_or_default().to_string()} }
                                td { "{doc_title(doc)}" }
                                td { {doc_str(doc, &["severity"]).unwrap_or_default().to_string()} }
                                td { {doc_str(doc, &["status"]).unwrap_or_default().to_string()} }
                                td {
                                    if let (Some(id), Some(org)) = (doc_id(doc), org_id.clone()) {
                                        button {
                                            onclick: {
                                                let active = active.clone();
                                                let id = id.clone();
                                                move |_| {
                                                    let mut client = client_for(&active);
                                                    let id = id.clone();
                                                    let org = org.clone();
                                                    message.set(None);
                                                    spawn(async move {
                                                        match client.update_notification(&id, &NotificationsIDPutRequest { status: None, resolve: Some(true) }, Some(&org)).await {
                                                            Ok(_) => notifications.restart(),
                                                            Err(problem) => {
                                                                message.set(Some(problem.to_string()))
                                                            }
                                                        }
                                                    });
                                                }
                                            },
                                            "Resolve"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
    }
}

/// Notification settings of the selected organization: the rule set
/// returned by `GET /api/notificationsConf?org=...`.
#[component]
fn NotificationSettings(session: Signal<Option<Session>>, active: Session) -> Element {
    let org_id = active.org_id.clone();
    let client = client_for(&active);
    let conf = use_resource(move || {
        let mut client = client.clone();
        let org_id = org_id.clone();
        async move {
            match org_id {
                Some(id) => client.get_notifications_conf(Some(&id), None, None).await,
                None => Err(ApiError::MissingToken),
            }
        }
    });
    expire_session_on_auth_error(session, conf);

    rsx! {
        h2 { "Notification settings" }
        if active.org_id.is_none() {
            p { "Select an organization first (Organizations screen)." }
        }
        match &*conf.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(value)) => rsx! { JsonView { value: value.clone() } },
        }
    }
}

/// Path labels: list, create and delete. Labels group tunnels and
/// direct-internet links for path selection.
#[component]
fn PathLabelScreen(session: Signal<Option<Session>>, active: Session) -> Element {
    let mut name = use_signal(String::new);
    let mut description = use_signal(String::new);
    let mut color = use_signal(|| "#3366cc".to_string());
    let mut label_type = use_signal(|| "Tunnel".to_string());
    let mut message = use_signal(|| Option::<String>::None);
    let client = client_for(&active);
    let mut labels = use_resource(move || {
        let mut client = client.clone();
        async move { client.list_values("/api/pathlabels").await }
    });
    expire_session_on_auth_error(session, labels);

    let create = {
        let active = active.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let (n, d, c, t) = (
                name.read().clone(),
                description.read().clone(),
                color.read().clone(),
                label_type.read().clone(),
            );
            message.set(None);
            spawn(async move {
                match client
                    .create_path_label(
                        &PathLabelRequest {
                            name: n,
                            description: d,
                            color: c,
                            label_type: Some(t),
                        },
                        None,
                    )
                    .await
                {
                    Ok(_) => labels.restart(),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        h2 { "Path labels" }
        if let Some(text) = message.read().clone() {
            p { class: "error", "{text}" }
        }
        match &*labels.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No path labels yet." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "Description" }
                            th { "Color" }
                            th { "Type" }
                            th {}
                        }
                    }
                    tbody {
                        for doc in list.iter() {
                            tr {
                                key: "{doc_title(doc)}",
                                td { "{doc_title(doc)}" }
                                td { {doc_str(doc, &["description"]).unwrap_or_default().to_string()} }
                                td { {doc_str(doc, &["color"]).unwrap_or_default().to_string()} }
                                td { {doc_str(doc, &["type"]).unwrap_or_default().to_string()} }
                                td {
                                    if let Some(id) = doc_id(doc) {
                                        button { class: "danger",
                                            onclick: {
                                                let active = active.clone();
                                                let id = id.clone();
                                                move |_| {
                                                    let mut client = client_for(&active);
                                                    let path = format!("/api/pathlabels/{id}");
                                                    message.set(None);
                                                    spawn(async move {
                                                        match client.delete_value(&path).await {
                                                            Ok(()) => labels.restart(),
                                                            Err(problem) => {
                                                                message.set(Some(problem.to_string()))
                                                            }
                                                        }
                                                    });
                                                }
                                            },
                                            "Delete"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        form { class: "card", onsubmit: create,
            h3 { "Create path label" }
            label { "Name"
                input {
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            label { "Description"
                input {
                    value: "{description}",
                    oninput: move |event| description.set(event.value()),
                }
            }
            label { "Color"
                input {
                    value: "{color}",
                    oninput: move |event| color.set(event.value()),
                }
            }
            label { "Type"
                select {
                    value: "{label_type}",
                    oninput: move |event| label_type.set(event.value()),
                    option { value: "Tunnel", "Tunnel" }
                    option { value: "DIA", "DIA" }
                }
            }
            button { r#type: "submit", "Create" }
        }
    }
}

/// One lazily-loaded JSON section of the device detail screen
/// (configuration, status, health, statistics, logs, ...).
#[component]
fn DeviceJsonSection(
    session: Signal<Option<Session>>,
    active: Session,
    title: &'static str,
    path: String,
) -> Element {
    let client = client_for(&active);
    let data = use_resource(move || {
        let mut client = client.clone();
        let path = path.clone();
        async move { client.get_value(&path).await }
    });
    expire_session_on_auth_error(session, data);

    rsx! {
        h3 { "{title}" }
        match &*data.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(value)) => rsx! { JsonView { value: value.clone() } },
        }
    }
}

/// Returns the device `interfaces` array with `gateway6`
/// set (or removed, when `gateway6` is empty) on the
/// interface with `dev_id`, preserving every other field
/// of every interface verbatim: the typed `Interface`
/// model does not carry the whole stored shape, so the
/// edit runs on the raw document (F57). An unknown
/// `dev_id` returns the array unchanged.
fn with_gateway6(interfaces: &Value, dev_id: &str, gateway6: &str) -> Value {
    let mut next = interfaces.clone();
    if let Some(list) = next.as_array_mut() {
        for iface in list.iter_mut() {
            if iface.get("devId").and_then(Value::as_str) == Some(dev_id) {
                if let Some(obj) = iface.as_object_mut() {
                    if gateway6.trim().is_empty() {
                        obj.remove("gateway6");
                    } else {
                        obj.insert(
                            "gateway6".into(),
                            Value::String(gateway6.trim().to_string()),
                        );
                    }
                }
            }
        }
    }
    next
}

/// Parses a metric input (F60): empty is `None`
/// (cleared / auto-assigned), otherwise an integer in
/// `0 <= metric < 2_000_000_000`, mirroring the backend
/// save-time validation.
fn parse_metric_input(text: &str) -> Result<Option<i64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let metric: i64 = text
        .parse()
        .map_err(|_| format!("metric {text} is not an integer"))?;
    if !(0..2_000_000_000).contains(&metric) {
        return Err(format!(
            "metric {metric} must be at least 0 and below 2000000000 (the link-monitor down watermark)"
        ));
    }
    Ok(Some(metric))
}

/// Returns the device `interfaces` array with `metric`
/// set (as a number, the stored auto-metric shape) or
/// removed on the interface with `dev_id`, preserving
/// every other field verbatim (F60).
fn with_metric(interfaces: &Value, dev_id: &str, metric: Option<i64>) -> Value {
    let mut next = interfaces.clone();
    if let Some(list) = next.as_array_mut() {
        for iface in list.iter_mut() {
            if iface.get("devId").and_then(Value::as_str) == Some(dev_id) {
                if let Some(obj) = iface.as_object_mut() {
                    match metric {
                        Some(metric) => {
                            obj.insert("metric".into(), Value::from(metric));
                        }
                        None => {
                            obj.remove("metric");
                        }
                    }
                }
            }
        }
    }
    next
}

/// One interface row of the WAN IPv6 gateway section:
/// shows the stored addressing and edits `gateway6`
/// (F57 extension; empty clears it). Client-side check
/// is only that a non-empty value parses as a bare IPv6
/// literal -- the backend enforces the pairing rules
/// (valid `addr6`, WAN type) and its error is shown.
#[component]
fn WanGateway6Row(
    session: Signal<Option<Session>>,
    active: Session,
    id: String,
    interfaces: Value,
    iface: Value,
    on_saved: EventHandler<()>,
) -> Element {
    let dev_id = iface
        .get("devId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let name = iface
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let kind = iface
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let addr6 = iface
        .get("addr6")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            let ip = iface.get("IPv6").and_then(Value::as_str)?;
            let mask = iface.get("IPv6Mask")?;
            let mask = mask
                .as_str()
                .map(str::to_string)
                .or_else(|| mask.as_i64().map(|n| n.to_string()))?;
            Some(format!("{ip}/{mask}"))
        })
        .unwrap_or_default();
    let stored = iface
        .get("gateway6")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let stored_metric = iface
        .get("metric")
        .map(|value| match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        })
        .unwrap_or_default();
    let mut gateway6 = use_signal(|| stored.clone());
    let mut metric = use_signal(|| stored_metric.clone());
    let mut message = use_signal(|| Option::<String>::None);
    let save = {
        let active = active.clone();
        let id = id.clone();
        let dev_id = dev_id.clone();
        move |_| {
            let value = gateway6.read().trim().to_string();
            if !value.is_empty() && value.parse::<std::net::Ipv6Addr>().is_err() {
                message.set(Some(format!("gateway6 {value} is not a bare IPv6 address")));
                return;
            }
            let metric_value = match parse_metric_input(&metric.read()) {
                Ok(metric) => metric,
                Err(problem) => {
                    message.set(Some(problem));
                    return;
                }
            };
            let mut client = client_for(&active);
            let id = id.clone();
            let next = with_metric(
                &with_gateway6(&interfaces, &dev_id, &value),
                &dev_id,
                metric_value,
            );
            message.set(None);
            spawn(async move {
                match client
                    .update_value(
                        &format!("/api/devices/{id}"),
                        &serde_json::json!({ "interfaces": next }),
                    )
                    .await
                {
                    Ok(_) => on_saved.call(()),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };
    let _ = session;
    rsx! {
        tr {
            td { "{name}" }
            td { "{dev_id}" }
            td { "{kind}" }
            td { "{addr6}" }
            td {
                input {
                    value: "{gateway6}",
                    placeholder: "fe80::1",
                    oninput: move |event| gateway6.set(event.value()),
                }
            }
            td {
                input {
                    r#type: "number",
                    min: "0",
                    max: "1999999999",
                    step: "1",
                    value: "{metric}",
                    placeholder: "100",
                    oninput: move |event| metric.set(event.value()),
                }
            }
            td {
                button { onclick: save, "Save" }
                if let Some(text) = message.read().clone() {
                    p { class: "error", "{text}" }
                }
            }
        }
    }
}

/// Device detail extras: apply / delete actions, static routes,
/// edge loopbacks and the JSON sub-resources of a device.
#[component]
fn DeviceSections(session: Signal<Option<Session>>, active: Session, id: String) -> Element {
    let view = use_context::<Signal<View>>();
    let mut view = view;
    let mut message = use_signal(|| Option::<String>::None);
    let mut destination = use_signal(String::new);
    let mut gateway = use_signal(String::new);
    let mut ifname = use_signal(String::new);
    let mut metric = use_signal(String::new);
    let mut lb_name = use_signal(String::new);
    let mut lb_ip = use_signal(String::new);
    let mut confirming_rotation = use_signal(|| false);
    let client = client_for(&active);
    let routes_client = client.clone();
    let device_id = id.clone();
    let mut routes = use_resource(move || {
        let mut client = routes_client.clone();
        let device_id = device_id.clone();
        async move {
            client
                .list_device_static_routes(&device_id, None, None, None)
                .await
        }
    });
    expire_session_on_auth_error(session, routes);

    // Edge loopbacks (ED-16) live in the device document's
    // `edgeLoopbacks` field, which the typed device model
    // does not carry; the section reads the full document
    // and parses the field, and writes the whole list back
    // through the generic device update — the fork's own
    // DeviceInfo page does the same.
    let loopbacks_client = client.clone();
    let device_id = id.clone();
    let mut loopbacks = use_resource(move || {
        let mut client = loopbacks_client.clone();
        let device_id = device_id.clone();
        async move {
            let document = client
                .get_value(&format!("/api/devices/{device_id}"))
                .await?;
            let entries = document
                .get("edgeLoopbacks")
                .cloned()
                .unwrap_or(Value::Null);
            Ok(serde_json::from_value::<Vec<EdgeLoopback>>(entries).unwrap_or_default())
        }
    });
    expire_session_on_auth_error(session, loopbacks);

    // WAN IPv6 gateways (F57): the raw interfaces array,
    // edited in place by WanGateway6Row so unmodelled
    // stored fields survive (see with_gateway6).
    let interfaces_client = client.clone();
    let device_id = id.clone();
    let mut interfaces = use_resource(move || {
        let mut client = interfaces_client.clone();
        let device_id = device_id.clone();
        async move {
            let document = client
                .get_value(&format!("/api/devices/{device_id}"))
                .await?;
            Ok(document
                .get("interfaces")
                .cloned()
                .unwrap_or(Value::Array(Vec::new())))
        }
    });
    expire_session_on_auth_error(session, interfaces);

    let apply = {
        let active = active.clone();
        let id = id.clone();
        move |_| {
            let mut client = client_for(&active);
            let id = id.clone();
            message.set(None);
            spawn(async move {
                match client
                    .apply_device(&id, &DeviceCommand::default(), None)
                    .await
                {
                    Ok(device) => {
                        // F81: disclosure notes are part of
                        // the apply result, shown verbatim.
                        let notes = device.apply_notes();
                        if notes.is_empty() {
                            message.set(Some("Configuration apply requested.".to_string()))
                        } else {
                            message.set(Some(format!(
                                "Configuration apply requested. Apply notes:\n{}",
                                notes.join("\n")
                            )))
                        }
                    }
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    let delete = {
        let active = active.clone();
        let id = id.clone();
        move |_| {
            let mut client = client_for(&active);
            let id = id.clone();
            message.set(None);
            spawn(async move {
                match client.delete_device(&id, None, None).await {
                    Ok(()) => view.set(View::Devices),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    // Device-token rotation (F10): two-step confirmation,
    // because the semantics matter — a connected agent
    // reconnects with the new token and the old one stops
    // working, while an offline device keeps the old token
    // until it next connects and receives the rotation.
    let rotate_token = {
        let active = active.clone();
        let id = id.clone();
        move |_| {
            if !*confirming_rotation.read() {
                confirming_rotation.set(true);
                message.set(Some(
                    "Rotate this device's token? A connected agent reconnects \
                     with the new token and the old one stops working. An \
                     offline device keeps the old token until it next \
                     connects. Click \"Confirm token rotation\" to proceed."
                        .to_string(),
                ));
                return;
            }
            confirming_rotation.set(false);
            let mut client = client_for(&active);
            let id = id.clone();
            message.set(None);
            spawn(async move {
                match client
                    .create_value(
                        &format!("/api/devices/{id}/rotate-token"),
                        &serde_json::json!({}),
                    )
                    .await
                {
                    Ok(outcome) => {
                        let status = outcome
                            .get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("pending");
                        let detail = outcome
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        message.set(Some(format!("Token rotation {status}. {detail}")));
                    }
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    let add_route = {
        let active = active.clone();
        let id = id.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let id = id.clone();
            let org = active.org_id.clone().unwrap_or_default();
            let (d, g, i, m) = (
                destination.read().clone(),
                gateway.read().clone(),
                ifname.read().clone(),
                metric.read().clone(),
            );
            let metric = match parse_metric_input(&m) {
                Ok(metric) => metric.map(|metric| metric.to_string()),
                Err(problem) => {
                    message.set(Some(problem));
                    return;
                }
            };
            message.set(None);
            spawn(async move {
                match client
                    .create_device_static_route(
                        &id,
                        &StaticRouteRequest {
                            destination: Some(d),
                            gateway: Some(g),
                            ifname: Some(i),
                            metric,
                            ..Default::default()
                        },
                        &org,
                    )
                    .await
                {
                    Ok(_) => routes.restart(),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    let add_loopback = {
        let active = active.clone();
        let id = id.clone();
        move |event: FormEvent| {
            event.prevent_default();
            let mut client = client_for(&active);
            let id = id.clone();
            let mut next = match &*loopbacks.read() {
                Some(Ok(list)) => list.clone(),
                _ => Vec::new(),
            };
            next.push(EdgeLoopback {
                name: Some(lb_name.read().clone()),
                ip: Some(lb_ip.read().clone()),
            });
            message.set(None);
            spawn(async move {
                match client
                    .update_device(
                        &id,
                        &DeviceRequest {
                            edge_loopbacks: Some(next),
                            ..Default::default()
                        },
                        None,
                        None,
                    )
                    .await
                {
                    Ok(_) => loopbacks.restart(),
                    Err(problem) => message.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        div { class: "bar",
            button { onclick: apply, "Apply configuration" }
            button { onclick: rotate_token,
                if *confirming_rotation.read() { "Confirm token rotation" } else { "Rotate device token" }
            }
            button { class: "danger", onclick: delete, "Delete device" }
        }
        if let Some(text) = message.read().clone() {
            p { "{text}" }
        }
        h3 { "Static routes" }
        match &*routes.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No static routes." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Destination" }
                            th { "Gateway" }
                            th { "Interface" }
                            th { "Metric" }
                            th {}
                        }
                    }
                    tbody {
                        for route in list.iter() {
                            tr {
                                key: "{route.id.clone().unwrap_or_else(|| route.destination.clone().unwrap_or_default())}",
                                td { {route.destination.clone().unwrap_or_default()} }
                                td { {route.gateway.clone().unwrap_or_default()} }
                                td { {route.ifname.clone().unwrap_or_default()} }
                                td { {route.metric.clone().unwrap_or_default()} }
                                td {
                                    if let Some(route_id) = route.id.clone() {
                                        button { class: "danger",
                                            onclick: {
                                                let active = active.clone();
                                                let device = id.clone();
                                                let route_id = route_id.to_string();
                                                move |_| {
                                                    let mut client = client_for(&active);
                                                    let (device, route_id) = (device.clone(), route_id.clone());
                                                    message.set(None);
                                                    spawn(async move {
                                                        match client.delete_device_static_route(&device, &route_id, None).await {
                                                            Ok(()) => routes.restart(),
                                                            Err(problem) => {
                                                                message.set(Some(problem.to_string()))
                                                            }
                                                        }
                                                    });
                                                }
                                            },
                                            "Delete"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        form { class: "card", onsubmit: add_route,
            h4 { "Add static route" }
            label { "Destination (CIDR)"
                input {
                    value: "{destination}",
                    oninput: move |event| destination.set(event.value()),
                }
            }
            label { "Gateway"
                input {
                    value: "{gateway}",
                    oninput: move |event| gateway.set(event.value()),
                }
            }
            label { "Interface"
                input {
                    value: "{ifname}",
                    oninput: move |event| ifname.set(event.value()),
                }
            }
            label { "Metric"
                input {
                    value: "{metric}",
                    oninput: move |event| metric.set(event.value()),
                }
            }
            button { r#type: "submit", "Add route" }
        }
        h3 { "Edge loopbacks" }
        match &*loopbacks.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { "No edge loopbacks." } },
            Some(Ok(list)) => rsx! {
                table {
                    thead {
                        tr {
                            th { "Name" }
                            th { "IP address" }
                            th {}
                        }
                    }
                    tbody {
                        for (index, entry) in list.iter().enumerate() {
                            tr {
                                key: "{index}",
                                td { {entry.name.clone().unwrap_or_default()} }
                                td { {entry.ip.clone().unwrap_or_default()} }
                                td {
                                    button { class: "danger",
                                        onclick: {
                                            let active = active.clone();
                                            let device = id.clone();
                                            let mut next = list.clone();
                                            next.remove(index);
                                            move |_| {
                                                let mut client = client_for(&active);
                                                let device = device.clone();
                                                let next = next.clone();
                                                message.set(None);
                                                spawn(async move {
                                                    match client
                                                        .update_device(
                                                            &device,
                                                            &DeviceRequest {
                                                                edge_loopbacks: Some(next),
                                                                ..Default::default()
                                                            },
                                                            None,
                                                            None,
                                                        )
                                                        .await
                                                    {
                                                        Ok(_) => loopbacks.restart(),
                                                        Err(problem) => {
                                                            message.set(Some(problem.to_string()))
                                                        }
                                                    }
                                                });
                                            }
                                        },
                                        "Delete"
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        form { class: "card", onsubmit: add_loopback,
            h4 { "Add Edge Loopback" }
            label { "Name"
                input {
                    value: "{lb_name}",
                    oninput: move |event| lb_name.set(event.value()),
                }
            }
            label { "IP address"
                input {
                    value: "{lb_ip}",
                    oninput: move |event| lb_ip.set(event.value()),
                }
            }
            button { r#type: "submit", "Add loopback" }
        }
        h3 { "WAN IPv6 gateways" }
        p {
            "Optional gateway6 per interface (IPv6 DIA steering, F57). "
            "Requires a valid IPv6 address (addr6) on a WAN interface; "
            "leave empty to clear. Metric is the shared WAN default-route "
            "priority (0 to 1999999999, lower wins; empty clears and may "
            "be auto-assigned). Takes effect on the next apply."
        }
        match &*interfaces.read() {
            None => rsx! { p { "Loading..." } },
            Some(Err(problem)) => rsx! { p { class: "error", "{problem}" } },
            Some(Ok(list)) => {
                let rows: Vec<Value> = list
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let all = list.clone();
                rsx! {
                    table {
                        thead {
                            tr {
                                th { "Name" }
                                th { "Interface" }
                                th { "Type" }
                                th { "IPv6 address" }
                                th { "gateway6" }
                                th { "Metric" }
                                th {}
                            }
                        }
                        tbody {
                            for iface in rows.iter() {
                                WanGateway6Row {
                                    key: "{iface.get(\"devId\").and_then(Value::as_str).unwrap_or_default()}",
                                    session,
                                    active: active.clone(),
                                    id: id.clone(),
                                    interfaces: all.clone(),
                                    iface: iface.clone(),
                                    on_saved: move |_| interfaces.restart(),
                                }
                            }
                        }
                    }
                }
            }
        }
        DeviceJsonSection {
            session,
            active: active.clone(),
            title: "Configuration",
            path: format!("/api/devices/{id}/configuration"),
        }
        DeviceJsonSection {
            session,
            active: active.clone(),
            title: "Status",
            path: format!("/api/devices/{id}/status"),
        }
        DeviceJsonSection {
            session,
            active: active.clone(),
            title: "Health",
            path: format!("/api/devices/{id}/health"),
        }
        DeviceJsonSection {
            session,
            active: active.clone(),
            title: "Statistics",
            path: format!("/api/devices/{id}/statistics"),
        }
        DeviceJsonSection {
            session,
            active: active.clone(),
            title: "Tunnels",
            path: format!("/api/devices/{id}/tunnels"),
        }
        DeviceJsonSection {
            session,
            active,
            title: "Logs",
            path: format!("/api/devices/{id}/logs"),
        }
    }
}

/// Registration and e-mail verification forms.
///
/// Registration creates the account and an unverified user; the
/// backend mails a verification link carrying the user id and a
/// token, which the second form submits to
/// `POST /api/users/verify-account`.
#[component]
fn RegisterScreen(base_url: Signal<String>, show_register: Signal<bool>) -> Element {
    let mut show_register = show_register;
    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut first_name = use_signal(String::new);
    let mut last_name = use_signal(String::new);
    let mut job_title = use_signal(String::new);
    let mut account_name = use_signal(String::new);
    let mut country = use_signal(String::new);
    let mut company_size = use_signal(String::new);
    let mut service_type = use_signal(String::new);
    let mut num_sites = use_signal(String::new);
    let captcha_policy = use_signal(|| CaptchaPolicy {
        ready: false,
        enforced: true,
    });
    let captcha_token = use_signal(String::new);
    let mut captcha_reset = use_signal(|| 0_u32);
    let mut verify_id = use_signal(String::new);
    let mut verify_token = use_signal(String::new);
    let mut message = use_signal(|| Option::<String>::None);
    let mut error = use_signal(|| Option::<String>::None);

    let register = {
        move |event: FormEvent| {
            event.prevent_default();
            let target = base_url.read().clone();
            let fields = (
                email.read().clone(),
                password.read().clone(),
                first_name.read().clone(),
                last_name.read().clone(),
                job_title.read().clone(),
                account_name.read().clone(),
                country.read().clone(),
                company_size.read().clone(),
                service_type.read().clone(),
                num_sites.read().clone(),
            );
            let captcha = {
                let token = captcha_token.read().clone();
                if token.is_empty() {
                    None
                } else {
                    Some(token)
                }
            };
            error.set(None);
            spawn(async move {
                let mut client = Client::with_options(target, true);
                let request = RegisterRequest {
                    email: fields.0,
                    password: fields.1,
                    user_first_name: fields.2,
                    user_last_name: fields.3,
                    user_job_title: fields.4,
                    user_phone_number: None,
                    account_name: fields.5,
                    country: fields.6,
                    company_size: fields.7,
                    service_type: fields.8,
                    num_sites: fields.9,
                    captcha,
                };
                match client.register(&request).await
                {
                    Ok(()) => message.set(Some(
                        "Registered. Open the verification link in your e-mail, then enter its id and token below."
                            .to_string(),
                    )),
                    Err(problem) => {
                        error.set(Some(problem.to_string()));
                        // The captcha token was consumed by the attempt;
                        // render a fresh widget for the next one.
                        let next = *captcha_reset.read() + 1;
                        captcha_reset.set(next);
                    }
                }
            });
        }
    };

    let verify = {
        move |event: FormEvent| {
            event.prevent_default();
            let target = base_url.read().clone();
            let (id, token) = (verify_id.read().clone(), verify_token.read().clone());
            error.set(None);
            spawn(async move {
                let mut client = Client::with_options(target, true);
                match client
                    .verify_account(&VerifyAccountRequest { id, token })
                    .await
                {
                    Ok(()) => {
                        message.set(Some("Account verified. You can log in now.".to_string()))
                    }
                    Err(problem) => error.set(Some(problem.to_string())),
                }
            });
        }
    };

    rsx! {
        form { class: "card", onsubmit: register,
            h2 { "Create account" }
            label { "E-mail"
                input {
                    value: "{email}",
                    oninput: move |event| email.set(event.value()),
                }
            }
            label { "Password"
                input {
                    r#type: "password",
                    value: "{password}",
                    oninput: move |event| password.set(event.value()),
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
            label { "Account (company) name"
                input {
                    value: "{account_name}",
                    oninput: move |event| account_name.set(event.value()),
                }
            }
            label { "Country (2-letter code)"
                input {
                    value: "{country}",
                    maxlength: "2",
                    oninput: move |event| country.set(event.value()),
                }
            }
            label { "Company size"
                input {
                    value: "{company_size}",
                    oninput: move |event| company_size.set(event.value()),
                }
            }
            label { "Service type"
                input {
                    value: "{service_type}",
                    oninput: move |event| service_type.set(event.value()),
                }
            }
            label { "Number of sites"
                input {
                    value: "{num_sites}",
                    oninput: move |event| num_sites.set(event.value()),
                }
            }
            TurnstileChallenge {
                base_url,
                policy: captcha_policy,
                token: captcha_token,
                reset_key: captcha_reset,
            }
            button {
                r#type: "submit",
                disabled: !captcha_policy.read().ready
                    || (captcha_policy.read().enforced && captcha_token.read().is_empty()),
                "Register"
            }
        }
        form { class: "card", onsubmit: verify,
            h3 { "Verify account" }
            label { "User id (from the verification link)"
                input {
                    value: "{verify_id}",
                    oninput: move |event| verify_id.set(event.value()),
                }
            }
            label { "Token (from the verification link)"
                input {
                    value: "{verify_token}",
                    oninput: move |event| verify_token.set(event.value()),
                }
            }
            button { r#type: "submit", "Verify" }
        }
        if let Some(text) = message.read().clone() {
            p { "{text}" }
        }
        if let Some(text) = error.read().clone() {
            p { class: "error", "{text}" }
        }
        p {
            a {
                href: "#",
                onclick: move |event: MouseEvent| {
                    event.prevent_default();
                    show_register.set(false);
                },
                "Back to login"
            }
        }
    }
}
