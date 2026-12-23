# api-client coverage — the golden master, operation by operation

This is the BE-02 checklist: every operation of the golden
master (`reference/golden-master.yaml`) and the `api-client`
method that covers it. The golden master declares **155
operations** across 100 paths, and all 155 carry an
`operationId`. (Until the PP-04 cleanup, patch 52, only 154
did — `GET /version` was the missing one — which is why counts
of "154 operationIds" and "155 operations" both appear in
older project documents; 155 is the true total.)

**All 155 operations are covered.** Five methods predate BE-02
(login, register, verify-account, public-config, list devices);
the other 150 were added by the BE-02 work (patch 26), grouped
by resource into the `client`/`models` submodule pairs of the
crate.

How to read the *typing* column:

- **typed** — request and response bodies are Rust structs
  mirroring the named golden master schemas (sparse and tolerant
  in the crate's established style: unmodelled properties are
  ignored, optional fields default to `None`).
- **partially typed** — the principal shape is typed, but some
  nested bodies are `serde_json::Value` because the golden
  master declares them as bare objects, one-of unions, or
  example-only shapes; the row's note says which.
- **untyped-by-spec** — the golden master itself types the body
  as a free-form object (no declared properties), so the client
  passes `serde_json::Value` through rather than inventing a
  type.

Where the golden master and the Rust backend disagree, the
client follows the backend's measured behaviour when the spec
shape cannot decode the backend's answer at all, and the spec
otherwise; every such case is listed under
[Disagreements](#disagreements-golden-master-vs-rust-backend)
at the bottom. Shared schemas that several resources embed
(`Dhcp`, `StaticRoute`, `PathLabel`, `FirewallRule*`,
`DeviceStatus`, `Filter`, …) are defined exactly once, in the
module of the resource that owns them.

## Pre-existing methods (before BE-02)

| operationId | METHOD /spec/path | client method | typing | notes |
|---|---|---|---|---|
| usersLoginPOST | POST /users/login | `login` | typed | JWT arrives in the `Refresh-JWT` response header; body is `LoginResponse`. |
| usersRegisterPOST | POST /users/register | `register` | typed | |
| usersVerifyAccountPOST | POST /users/verify-account | `verify_account` | typed | |
| publicConfigGET | GET /public/config | `public_config` | typed | The response schema is inline in the operation; modelled as `PublicConfig`. |
| devicesGET | GET /devices | `list_devices` | typed | The original signature takes no arguments, so the spec's query parameters (offset/limit/sort/filters/org) are not exposed; the signature is kept unchanged for API stability. |

## Version and configuration

| operationId | METHOD /spec/path | client method | typing | notes |
|---|---|---|---|---|
| versionGET | GET /version | `get_version` | typed | The `operationId` was added by the PP-04 cleanup (patch 52); before that this was the one operation without one. |
| configurationRestServersGET | GET /configuration/restServers | `get_rest_servers` | typed | `RestServers` is an array of URL strings; returned as `Vec<String>`. |

## Devices

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| devicesDELETE | DELETE /devices | `delete_devices` | typed | Body `DevicesDeleteRequest`; returns `()`. Backend answers 200, spec says 204 (see Disagreements). |
| devicesLatestVersionsGET | GET /devices/latestVersions | `get_device_latest_versions` | partially typed | `DeviceLatestVersion` accepts both the spec wrapper shape and the backend's flat version map (see Disagreements). |
| devicesApplyPOST | POST /devices/apply | `apply_devices` | typed | `DeviceCommand` → `ApplyJobsResponse`; `ids` accepts the spec's integers and the backend's string job ids (normalized to strings); backend's extra `errorCodes` kept. Backend only implements method `sync`. |
| devicesUpgdSchedPOST | POST /devices/upgdSched | `schedule_devices_upgrade` | untyped-by-spec | Response is a bare inline object with no named schema → `serde_json::Value`. Backend answers 202 `{}` (spec: 201). |
| devicesIdGET | GET /devices/{id} | `get_device` | typed | Implemented as the backend behaves: a single `Device`, not the spec's `[Device]` (see Disagreements). |
| devicesIdPUT | PUT /devices/{id} | `update_device` | typed | `DeviceRequest` → `Device`. `deviceStatus`/`advancedRouting` are bare/inline objects → `Value` fields. Backend ignores `org`/`allowOverlapping`. |
| devicesIdDELETE | DELETE /devices/{id} | `delete_device` | typed | Returns `()`. Backend answers 200, spec says 204; backend ignores `org`/`removeVrrp`. |
| devicesIdUpgdSchedPOST | POST /devices/{id}/upgdSched | `schedule_device_upgrade` | untyped-by-spec | Response is a bare inline object → `serde_json::Value`. Backend answers 202 `{}` (spec: 201). |
| devicesIdConfigurationGET | GET /devices/{id}/configuration | `get_device_configuration` | partially typed | Spec shape modelled (`DeviceConfiguration`), but the backend returns the device's last applied config document instead (see Disagreements); all fields optional. `DeviceConfigurationItem.params` is declared object but exemplified as array → `Value`. |
| devicesIdStatusGET | GET /devices/{id}/status | `get_device_status` | partially typed | Backend returns `{isConnected, state, running}`, not the spec's `{sync, connection, isApproved}` (see Disagreements); both shapes' fields are modelled, all optional. `lteStatus`/`wifiStatus` are bare objects → `Value`. |
| devicesIdRecoveryInfoGET | GET /devices/{id}/recoveryInfo | `get_device_recovery_info` | typed | `DeviceRecoveryInfo.token` also accepts the backend's `deviceToken` name (see Disagreements). |
| devicesIdCoordsPUT | PUT /devices/{id}/coords | `update_device_coords` | partially typed | `CoordsConfigs` both ways; `org` is a required query param. The backend answers with the full device document — `coords` is extracted from it (see Disagreements). |
| devicesIdCpuOptimizationGET | GET /devices/{id}/cpu-optimization | `get_device_cpu_optimization` | partially typed | Spec shape modelled (`CpuOptimization` + nested `CpuOptimizationHardwareInfo`), all fields optional; the backend returns the stored `cpuOptimization` value or `{"enabled": false}` (kept as an extra field) instead (see Disagreements). |
| devicesIdHardwarePUT | PUT /devices/{id}/hardware | `update_device_hardware` | typed | Inline objects with declared properties modelled as `DeviceHardwareRequest {powerSaving, vRouterCores}` → `DeviceHardwareResponse {jobId, message}`. The backend instead answers the full device document, so both response fields are `None` against it (see Disagreements). |
| devicesIdApplyPOST | POST /devices/{id}/apply | `apply_device` | typed | Implemented as the backend behaves: 200 + updated `Device`, no `ApplyJobsResponse` (see Disagreements). The `DeviceCommand` body is sent but ignored by the backend handler. |
| devicesIdSendPOST | POST /devices/{id}/send | `send_device_message` | partially typed | `DeviceSendRequest.params` and `DeviceSendResponse.message` are one-of unions → `Value`. The backend returns only the inner `message` payload, so the envelope fields are `None` against it (see Disagreements). |

Model notes (closure of 51 schemas):

- `Device` itself is the pre-existing sparse model in `models/mod.rs`; this group adds the rest of the family: `DeviceRequest`, `DeviceVersion`, `DeviceCpuInfo`, `DeviceDistro`, `DeviceSyncStatus`, `Interface`, `StaticRoute`, `Dhcp`/`DhcpRequest`/`DhcpOptionItem`/`DhcpMacAssign`, `FirewallRule`/`FirewallRuleRequest`/`FirewallRuleClassification`, `RoutingFilter`/`RoutingFilterRule`, `BgpConfigs`/`BgpNeighbor`, `PathLabel`, `UpgradeSchedule`, `OrganizationInfo`, `Filter`, plus the operation-specific types above.
- Left as `serde_json::Value` (partially typed): `Interface.configuration` (LTE/Wi-Fi one-of union; the `LteConfiguration`/`WifiConfiguration`/`WifiBand*` schemas are not expanded), `Interface.ospf` (inline object), `Interface.metric` (declared string, numeric in examples), `FirewallRuleClassification.source`/`destination` (any-of `FirewallClass*` unions; those wrapper schemas are not expanded), `RoutingCommandsCLI` fields (`custom`: declared a string, exemplified as an array of `{command}` objects), `StaticRoute.conditions`, `DeviceCommand.devices`/`meta` (bare objects), `DeviceRequest.deviceStatus`/`advancedRouting`.
- Spec-internal inconsistencies tolerated in the models: BGP `localASN`/`remoteASN`/timers are declared `string` but numeric in the examples (normalized to strings on decode); `DeviceLatestVersion`'s deadline property is spelled `versionDeadLite` in the schema but `versionDeadline` in its example (both accepted); `ApplyJobsResponse.ids` is declared integer[] (accepted, normalized to strings).

## Device sub-resources: static routes, DHCP, routing, interfaces, logs, BGP

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| devicesIdRoutesGET | GET /devices/{id}/routes | `get_device_routes` | typed | Response `DeviceRouteInformation` with nested `DeviceRouteOs` / `DeviceRouteVpp`. `DeviceRouteOs` also keeps `flags`/`mask`, which appear in the golden master's example but are not declared in the schema. |
| devicesIdRoutingOSPFGET | GET /devices/{id}/routing/ospf | `get_device_ospf` | typed | Response `OspfConfigs` (`custom` is the `RoutingCommandsCLI` string schema, modelled as `Option<String>`). |
| devicesIdRoutingOSPFPUT | PUT /devices/{id}/routing/ospf | `update_device_ospf` | typed | `org` query parameter is required in the spec and is a plain `&str`. See Disagreements for the backend response shape. |
| devicesIdInterfacesIdActionPOST | POST /devices/{id}/interfaces/{interfaceId}/action | `run_interface_action` | typed | `InterfaceOperationReq` is a `oneOf` (op=reset / op=pin); modelled typed as `op: String` + `params: Option<InterfaceOperationParams>` (params struct from the pin branch's declared properties, all four fields required). Response also models the backend's reset-branch `method`/`data` fields. |
| devicesIdInterfacesIdStatusGET | GET /devices/{id}/interfaces/{interfaceId}/status | `get_interface_status` | partially typed | `InterfaceStatus.status` is a `oneOf` of `LteStatus`, `WifiStatus` and the empty object → kept as `serde_json::Value`. `LteStatus` and `WifiStatus`/`WifiClient` are modelled as standalone structs; inside `LteStatus` the inline nested objects (signals, hardwareInfo, …) have no named schemas and stay `serde_json::Value`. |
| devicesIdLogsGET | GET /devices/{id}/logs | `get_device_logs` | typed | Response `DeviceLog`. |
| devicesIdPacketTracesGET | GET /devices/{id}/traces | `get_device_packet_traces` | partially typed | Backend shape modelled (see Disagreements): trace lines under `traces`, `deviceStatus` as a plain string; the spec's `logs` key is accepted as an alias. The spec's `DeviceStatus`/`DeviceSyncStatus` structs are modelled but not used by this response. |
| devicesIdBgpStatusGET | GET /devices/{id}/bgp/status | `get_device_bgp_status` | partially typed | `DeviceBgpStatus.status` is declared inline in the spec (`time`, `neighbors`) but the backend returns the agent's cached/live message of no fixed shape → kept as `serde_json::Value`. |
| devicesIdStaticroutesGET | GET /devices/{id}/staticroutes | `list_device_static_routes` | typed | Response `Vec<StaticRoute>`; `conditions[]` and its `via` are inline in the schema and modelled as `StaticRouteCondition` / `StaticRouteVia`. |
| devicesIdStaticroutesPOST | POST /devices/{id}/staticroutes | `create_device_static_route` | typed | `org` query parameter is required in the spec and is a plain `&str`. See Disagreements for status code / response shape. |
| devicesIdStaticroutesRouteDELETE | DELETE /devices/{id}/staticroutes/{route} | `delete_device_static_route` | typed | Returns `()`. See Disagreements for the backend status code. |
| devicesIdStaticroutesRoutePATCH | PATCH /devices/{id}/staticroutes/{route} | `update_device_static_route` | typed | `StaticRouteRequest.conditions` is a single object (unlike `StaticRoute.conditions`, an array) and is modelled as `StaticRouteRequestCondition`. See Disagreements for the backend response shape. |
| devicesIdDhcpGET | GET /devices/{id}/dhcp | `list_device_dhcp` | typed | Response `Vec<Dhcp>` with nested `DhcpOptionItem` / `DhcpMacAssign`. |
| devicesIdDhcpPOST | POST /devices/{id}/dhcp | `create_device_dhcp` | typed | Request `DhcpRequest` (required: `interface`, `rangeStart`, `rangeEnd`). See Disagreements for status code / response shape. |
| devicesIdDhcpDhcpIdGET | GET /devices/{id}/dhcp/{dhcpId} | `get_device_dhcp` | typed | Response `Dhcp`. This is the one DHCP operation whose backend response matches the spec (the stored entry itself). |
| devicesIdDhcpDhcpIdPUT | PUT /devices/{id}/dhcp/{dhcpId} | `update_device_dhcp` | typed | See Disagreements for status code / response shape. |
| devicesIdDhcpDhcpIdDELETE | DELETE /devices/{id}/dhcp/{dhcpId} | `delete_device_dhcp` | typed | Returns `()`; `force` is the spec's string query parameter, passed through as `Option<&str>`. See Disagreements for the backend status code. |
| devicesIdDhcpDhcpIdPATCH | PATCH /devices/{id}/dhcp/{dhcpId} | `patch_device_dhcp` | typed | No request body per spec (see Disagreements). |

## Statistics, tunnels, peers

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| devicesStatisticsGET | GET /devices/statistics | `get_devices_statistics(org, start_time, end_time)` | typed | Returns `Vec<DeviceStatistics>`; the schema's only declared property is the free-form `status` object, kept as `serde_json::Value`. See Disagreements for the backend's response shape. |
| devicesIdStatisticsGET | GET /devices/{id}/statistics | `get_device_statistics(id, org, ifnum, start_time, end_time)` | typed | Same `DeviceStatistics` model as above. |
| devicesIdTunnelStatisticsGET | GET /devices/{id}/tunnelstats | `get_device_tunnel_statistics(id, org, tunnelnum, start_time, end_time)` | untyped-by-spec | `TunnelStatistics` declares NO properties (example only), so rows are `Vec<serde_json::Value>`. |
| devicesIdHealthGET | GET /devices/{id}/health | `get_device_health(id, org, start_time, end_time)` | untyped-by-spec | `DeviceHealth` declares NO properties (example only), so rows are `Vec<serde_json::Value>`. See Disagreements for the backend's response shape. |
| tunnelsGET | GET /tunnels | `list_tunnels(offset, limit, sort_field, sort_order, filters, response, org)` | partially typed | `Tunnel`: scalar fields typed; the object-typed endpoint properties (`deviceA/B`, `interfaceA/B`, details, `tunnelStatusA/B`) declare no sub-properties and are kept as `serde_json::Value`. |
| tunnelsDELETE | DELETE /tunnels/{tunnelId} | `delete_tunnel(tunnel_id, org)` | typed | Spec declares 200 WITH a `Tunnel` body (not 204); the client returns `Tunnel`. See Disagreements. |
| tunnelsNotificationsPUT | PUT /tunnels/notifications | `update_tunnels_notifications(&TunnelsNotificationsPut)` | partially typed | Request fully typed (`TunnelsNotificationsPut` incl. the inline notifications object as `TunnelNotifications` / `TunnelNotificationsSchema`). Response: spec declares 202 `ApplyJobsResponse` AND 204 empty; empty body decodes as `None`. The method returns `Option<serde_json::Value>`: although the spec names `ApplyJobsResponse`, the backend's `singleton_put` answers the stored notifications document (see Disagreements), which an `ApplyJobsResponse` could not decode — so the pass-through type is the honest one here. Empty body → `None`. |
| devicesIdTunnelsGET | GET /devices/{id}/tunnels | `list_device_tunnels(id, org)` | partially typed | Same `Tunnel` model as `tunnelsGET`. |
| peersGET | GET /peers | `list_peers(offset, limit, org)` | typed | `Vec<Peer>`; the enum-typed Peer properties (`PeerDhGroup`, `PeerCryptoAlg`, `PeerKeySize`, `PeerIntegAlg`, `PeerProtocol`) are modelled as `String` per group conventions. |
| peersPOST | POST /peers | `create_peer(&Peer, org)` | typed | Spec uses the `Peer` schema itself as the request body. Backend answers 201 (spec declares 200); the transport accepts any 2xx. |
| peersIdPUT | PUT /peers/{id} | `update_peer(id, &Peer, org)` | typed | Returns `PeersIdPUTResponse` (`updatedPeer: Peer`, `reconstructedTunnels: i64`). See Disagreements. |
| peersIdDelete | DELETE /peers/{id} | `delete_peer(id, &Peer, org)` | typed | Spec declares a `Peer` request body on this DELETE and 204 no-content; the client sends the body as declared and returns `()`. See Disagreements. |

## MultiLink and firewall policies

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| mlpoliciesGET | GET /mlpolicies | list_ml_policies | typed | offset/limit/org query params via push_opt; response `[MLPolicy]` |
| mlpoliciesPOST | POST /mlpolicies | create_ml_policy | typed | body MLPolicyRequest; 201 MLPolicy |
| mlpoliciesIdGET | GET /mlpolicies/{id} | get_ml_policy | typed | |
| mlpoliciesIdPUT | PUT /mlpolicies/{id} | update_ml_policy | typed | spec allows 200/201; both decode as MLPolicy |
| mlpoliciesIdDELETE | DELETE /mlpolicies/{id} | delete_ml_policy | typed | returns (); empty success body decoded as null |
| mlpoliciesListGET | GET /mlpolicies/list | list_ml_policy_summaries | typed | response `[MLPolicyList]` |
| mlpoliciesMetaGET | GET /mlpolicies/meta | list_ml_policy_meta | typed | response `[MLPolicyMetaData]` with PolicyInstallCount |
| firewallPoliciesGET | GET /firewallpolicies | list_firewall_policies | typed | offset/limit/org query params via push_opt; response `[FirewallPolicy]` |
| firewallPoliciesPOST | POST /firewallpolicies | create_firewall_policy | typed | body FirewallPolicyRequest; 201 FirewallPolicy |
| firewallPoliciesIdGET | GET /firewallpolicies/{id} | get_firewall_policy | typed | |
| firewallPoliciesIdPUT | PUT /firewallpolicies/{id} | update_firewall_policy | typed | spec allows 200/201; both decode as FirewallPolicy |
| firewallPoliciesIdDELETE | DELETE /firewallpolicies/{id} | delete_firewall_policy | typed | returns (); empty success body decoded as null |
| firewallPoliciesListGET | GET /firewallpolicies/list | list_firewall_policy_summaries | typed | response `[FirewallPolicyList]` |
| firewallPoliciesMetaGET | GET /firewallpolicies/meta | list_firewall_policy_meta | typed | response `[FirewallPolicyMetaData]` with PolicyInstallCount |

## Typing notes

- All 28 schemas in the closure are modelled as typed structs/enums; nothing falls back to `serde_json::Value`, and there are no untyped-by-spec or partially typed items in this group.
- `MLClassification` is a serde untagged enum over `MLClassPrefix` / `MLClassApp` / `MLClassCategory`. The variants are distinguishable: `prefix` vs `application` wrapper keys, and within `application` the disjoint required fields (`appId` vs the category/serviceClass/importance triple).
- `FirewallRuleClassification.source` / `.destination` are serde untagged enums (`FirewallSourceClass` / `FirewallDestinationClass`) over `FirewallClassIpPort` / `FirewallClassIpProtoPort` / `FirewallClassTrafficId` / `FirewallClassTrafficTags`; variants are distinguished by their wrapper keys (`ipPort`, `ipProtoPort`, `trafficId`, `trafficTags`).
- `MLAction.links` items are a serde untagged enum `Links` over `LinksRequest` (path labels by name, strings) / `LinksResponse` (resolved `PathLabel` objects); the element type makes the shapes distinguishable.
- The classification wrapper structs (`MLClassPrefix`, `MLClassApp`, `MLClassCategory`, `FirewallClass*`) declare no `required` list in the golden master, but their single wrapper field is modelled as required (plain): the wrapper key is the union discriminator, and an absent key would make the untagged unions ambiguous.
- Enum-valued fields (`direction`, `inbound`, `action`, `order`, `fallback`, `protocol`, `importance`, `PathLabel.type`, `Protocol` entries in `FirewallIpProtoPort.protocols`) are modelled as `String` with the known values named in doc comments, per group convention.
- `Protocol` (string enum `tcp`/`udp`/`icmp`) has no struct form; it is represented by the `Vec<String>` field `FirewallIpProtoPort.protocols`.

## QoS policies

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| qosPoliciesGET | GET /qosPolicies | `list_qos_policies(offset, limit, org)` | typed | Returns `Vec<QOSPolicy>`; query params sent in spec order (offset, limit, org). |
| qosPoliciesPOST | POST /qosPolicies | `create_qos_policy(&QosPolicyRequest, org)` | partially typed | Returns `QOSPolicy` (201). `outbound`/`inbound` are `Option<serde_json::Value>` — see partially-typed note below. |
| qosPoliciesIdGET | GET /qosPolicies/{id} | `get_qos_policy(id, org)` | partially typed | Same `QOSPolicy` shape as the list. |
| qosPoliciesIdPUT | PUT /qosPolicies/{id} | `update_qos_policy(id, &QosPolicyRequest, org)` | partially typed | Spec declares both 201 and 200 with `QOSPolicy`; the client accepts any 2xx. |
| qosPoliciesIdDELETE | DELETE /qosPolicies/{id} | `delete_qos_policy(id, org)` | typed | Returns `()`; spec says 204 no-content (backend answers 200 with an empty body — see Disagreements). |
| qosPoliciesListGET | GET /qosPolicies/list | `list_qos_policy_summaries(offset, limit, org)` | typed | Returns `Vec<QOSPolicyList>` (`_id` + `name` only). |
| qosPoliciesMetaGET | GET /qosPolicies/meta | `list_qos_policy_meta(org)` | typed | Returns `Vec<QOSPolicyMetaData>` with nested `PolicyInstallCount`. Only the `org` query param exists on this operation (no offset/limit, unlike `/list`). The backend implemented the fork's meta view in patch 29 (BE-04) — see Disagreements. |
| qosTrafficMapGET | GET /qosTrafficMap | `get_qos_traffic_map(org)` | untyped-by-spec | `QOSTrafficMap` declares no properties (free-form map, example only) → `serde_json::Value`. |
| qosTrafficMapPUT | PUT /qosTrafficMap | `update_qos_traffic_map(&serde_json::Value, org)` | untyped-by-spec | `QosTrafficMapRequest` declares no properties (free-form map, example only) → `serde_json::Value` in and out. |

Partially typed: in `QOSPolicy` and `QosPolicyRequest`, the `outbound`
and `inbound` rule sets are declared in the golden master as plain
`type: object` with **no properties** (and no nested named schema
exists for them anywhere in the spec), so they are carried as
`Option<serde_json::Value>` while every declared scalar field is
typed. `PolicyInstallCount` (the one nested named schema in the
closure) is a fully typed struct; because all three policy
families share that schema, it is defined once in
`models/policies.rs` and reused by `QOSPolicyMetaData` rather than
duplicated in `models/qos.rs`.

## Path labels, link monitors, VRRP

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| pathlabelsGET | GET /pathlabels | list_path_labels | typed | `Vec<PathLabel>`; query offset/limit/org in spec order |
| pathlabelsPOST | POST /pathlabels | create_path_label | typed | Body `PathLabelRequest`, returns `PathLabel` (201) |
| pathlabelsIdGET | GET /pathlabels/{id} | get_path_label | typed | Returns `PathLabel` |
| pathlabelsIdPUT | PUT /pathlabels/{id} | update_path_label | typed | Body `PathLabelRequest`, returns `PathLabel` |
| pathlabelsIdDELETE | DELETE /pathlabels/{id} | delete_path_label | typed | Returns `()`; see disagreements on the status code |
| linkmonitorsGET | GET /linkmonitors | list_link_monitors | typed | `Vec<LinkMonitor>`; query offset/limit/org in spec order |
| linkmonitorsPOST | POST /linkmonitors | create_link_monitor | typed | Body `LinkMonitorRequest`, returns `LinkMonitor` (201) |
| linkmonitorsIdGET | GET /linkmonitors/{id} | get_link_monitor | typed | Returns `LinkMonitor` |
| linkmonitorsIdPUT | PUT /linkmonitors/{id} | update_link_monitor | typed | Body `LinkMonitorRequest`, returns `LinkMonitor` |
| linkmonitorsIdDELETE | DELETE /linkmonitors/{id} | delete_link_monitor | typed | Returns `()`; see disagreements on the status code |
| vrrpGET | GET /vrrp | list_vrrp_groups | partially typed | `Vec<VrrpGroupListItem>`; its `devices[].status` is declared as a bare `object` with no properties, so it is untyped-by-spec (`serde_json::Value`). Query org/deviceId in spec order |
| vrrpPOST | POST /vrrp | create_vrrp_group | typed | Body `VrrpGroup`; returns the inline response object as `VrrpGroupResponse` (`metadata` typed as `VrrpGroupPutPostResponse`); see disagreements |
| vrrpStatusGET | GET /vrrp/status | get_vrrp_status | typed | `VrrpStatus` is an array schema; items modelled as `VrrpStatusEntry` with typed nested `VrrpStatusDevice` / `VrrpStatusDeviceStatus` (wire name `adjusted_priority` kept literally). No parameters |
| vrrpIdGET | GET /vrrp/{id} | get_vrrp_group | typed | Returns `VrrpGroup` |
| vrrpIdPUT | PUT /vrrp/{id} | update_vrrp_group | typed | Body `VrrpGroup`; returns `VrrpGroupResponse`; see disagreements |
| vrrpIdDELETE | DELETE /vrrp/{id} | delete_vrrp_group | typed | Returns `()`; see disagreements on the status code |
| vrrpDeviceVrrpInterfacesGET | GET /vrrp/deviceVrrpInterfaces | list_vrrp_device_interfaces | typed | `Vec<VrrpDeviceInterfacesResponse>`; `virtualIp` is a required query parameter, `org` optional (spec order). `interfaces` modelled as a name-keyed map per the declared schema; see disagreements |

## Applications and app identifications

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| appstoreGET | GET /appstore | list_appstore_applications | typed | `filters` query param. Response `[Application]`; `ApplicationVersion.components` is an inline object whose `agent`/`manage` sub-objects declare no properties, so `components` is carried as `serde_json::Value` (partially typed at that leaf). |
| appstorePurchaseIdPOST | POST /appstore/purchase/{id} | purchase_application | typed | No request body. Returns `PurchasedApplication`. Backend answers 201 (spec declares 200); the transport accepts any 2xx, so no client impact. |
| appstorePurchasedGET | GET /appstore/purchased | list_purchased_applications | typed | Query params in spec order: `org`, `responseType`, `filters`. |
| appstorePurchasedIdGET | GET /appstore/purchased/{id} | get_purchased_application | typed | |
| appstorePurchasedIdPUT | PUT /appstore/purchased/{id} | update_purchased_application | untyped-by-spec (request) / typed (response) | Request schema `PurchasedApplicationConfigurationRequest` is `{type: object}` with no declared properties, so the body is `&serde_json::Value`. `PurchasedApplication.configuration` likewise declares no properties and is `Option<serde_json::Value>`. |
| appstorePurchasedIdDELETE | DELETE /appstore/purchased/{id} | delete_purchased_application | typed | Returns `()`. Spec declares 204; the backend's generic delete answers 200 with an empty body — both are accepted (empty body decodes as `null`). |
| appstorePurchasedIdStatusGet | GET /appstore/purchased/{id}/status | get_purchased_application_status | untyped-by-spec | Bare inline object response with no declared properties → `serde_json::Value`. The backend answers `{"status": <state-or-"unknown">}`, consistent with the untyped shape. |
| appstorePurchasedIdActionPOST | POST /appstore/purchased/{id}/action | run_purchased_application_action | partially typed | `ApplicationOperationReq` is its own schema (not `InterfaceOperationReq`): required `action: String` plus required `params`, where `params` is a plain object with no declared properties → `serde_json::Value`. The backend only reads `action` and stores it as the document's `state`. |
| appIdentificationsGET | GET /appidentifications | list_app_identifications | typed | Returns `Vec<AppIdentification>` per the backend — see Disagreements. Query params: `offset`, `limit`, `org`. |
| appIdentificationsPOST | POST /appidentifications | create_app_identification | typed | Body `AppIdentification`; `org` query param. Backend additionally stamps `kind: "custom"` on the stored document; not modelled. |
| appIdentificationsIdDELETE | DELETE /appidentifications/{id} | delete_app_identification | typed | Returns `()`. `org` query param. |
| appIdentificationsIdGET | GET /appidentifications/imported/{id} | get_imported_app_identification | typed | Backend 404s unless the stored document's `kind` is `imported`. |
| appIdentificationsIdPUT | PUT /appidentifications/imported/{id} | update_imported_app_identification | typed | Request schema name in the spec is exactly `AppIdentImpCustReq` (fields `category`, `serviceClass`, `importance`, all optional); used verbatim as the type name. |
| appIdentificationsCustomIdGET | GET /appidentifications/custom/{id} | get_custom_app_identification | typed | Backend 404s unless the stored document's `kind` is `custom`. |
| appIdentificationsCustomIdPUT | PUT /appidentifications/custom/{id} | update_custom_app_identification | typed | Body `AppIdentification`. |
| appIdentificationsIdResetPUT | PUT /appidentifications/imported/{id}/reset | reset_imported_app_identification | typed | Body `AppIdentification` per spec; the backend ignores the body and only clears the document's `modified` flag. |
| appIdentificationsInstalledGET | GET /appidentifications/installed | list_installed_app_identifications | typed | Returns `InstalledAppIdentifications` per spec — see Disagreements for the backend stub. Query params: `offset`, `limit`, `org`. |

Model notes:

- `AppIdentification` declares both `_id` and a plain `id` property in the spec. `_id` maps to `id` per the crate convention; the plain `id` property is kept as `legacy_id` so the two do not collide in serde.
- Enums (`importance`, `protocol`, `InstalledApplication.status`) are modelled as `String` per group conventions.
- `PurchasedApplication.app` / `org` are typed `Option<String>` per the schema's declared `type: string`, even though the schema example calls them "library object" / "organization object".

## Members and accounts

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| membersGET | GET /members | `list_members(offset, limit, q, state, sort)` | typed | Query params in spec order; `offset`/`limit` are `Option<i64>`, `q`/`state`/`sort` are `Option<&str>`, omitted when `None`. |
| membersPOST | POST /members | `create_member(&MemberRequest)` | typed | 201 → `Member`. Backend reads the address from `email` (alias of its `username` field). |
| membersIdGET | GET /members/{id} | `get_member(id)` | typed | Backend returns a single `Member` object, not the declared array — see Disagreements. |
| membersIdPUT | PUT /members/{id} | `update_member(id, &MemberRequest)` | typed | Backend merges the body into the stored member payload. |
| membersIdDELETE | DELETE /members/{id} | `delete_member(id)` | typed | Returns `()`. Backend answers 200 with an empty body instead of the declared 204 — see Disagreements. |
| membersIdResetMfaGET | GET /members/{id}/resetMfa | `reset_member_mfa(id)` | typed | Returns `()`. Backend answers 200 with `{}` instead of the declared 204 no-content — see Disagreements. |
| membersOptionsTypeGET | GET /members/options/{type} | `get_member_options(member_type)` | untyped (backend shape) | Returns `Vec<serde_json::Value>`; backend answers the fork's computed `{id, value}` option objects (patch 29, BE-04), not `[Member]` — see Disagreements. Path argument renamed to `member_type` (spec name `type` is a Rust keyword). |
| accountsGET | GET /accounts | `list_accounts(offset, limit)` | typed | `offset`/`limit` are `Option<i64>`, omitted when `None`. |
| accountsSelectPOST | POST /accounts/select | `select_account(&AccountSelectRequest)` | typed | 201 → `Account`; backend also rotates the JWT via the `Refresh-JWT` header (adopted by the shared transport). `AccountSelectRequest.account` is required, matching the backend's body struct. |
| accountsIdGET | GET /accounts/{id} | `get_account(id)` | typed | |
| accountsIdPUT | PUT /accounts/{id} | `update_account(id, &AccountRequest)` | typed | Backend merges the body into the stored account payload. |
| accountsIdSubscriptionStatusGET | GET /accounts/{id}/subscription-status | `get_account_subscription_status(id)` | partially typed | Returns `Account`, but the backend answers with only `isSubscriptionValid`, so all other fields are `None` — see Disagreements. |

Models: `Member`, `MemberRequest`, `Account`, `AccountRequest`,
`AccountSelectRequest` — all typed after the golden master
schemas of the same names. The spec's `Role` schema is a string
enum (`owner` / `manager` / `viewer`) and is represented as
`String` (`Member.role`), because the backend also stores
values outside that set (a new member's role defaults to
`"user"`). Neither `Member` nor `Account` declares a `required`
list in the spec, and the backend's documents are sparse
(`GET /members/{id}` returns the stored payload; the
subscription-status response carries one field), so every
field of both response models is `Option<T>`.

## Organizations, invoices, coupons

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| organizationsGET | GET /organizations | `list_organizations(offset, limit)` | typed | Returns `Vec<Organization>`; `offset`/`limit` are optional integer query params. |
| organizationsPOST | POST /organizations | `create_organization(&OrganizationRequest)` | typed | 201 → `Organization`. Backend also rotates the JWT (`Refresh-JWT`), adopted by the transport. |
| organizationsSelectPOST | POST /organizations/select | `select_organization(&OrganizationSelectRequest)` | typed | 201 → `Organization`. |
| organizationsIdGET | GET /organizations/{id} | `get_organization(id)` | typed | 200 → `Organization`. |
| organizationsIdPUT | PUT /organizations/{id} | `update_organization(id, &OrganizationRequest)` | typed | 200 → `Organization`. |
| organizationsIdDELETE | DELETE /organizations/{id} | `delete_organization(id)` | typed | Returns `()`; see Disagreements for the status code. |
| organizationsSummaryGET | GET /organizations/summary | `get_organization_summary(org)` | partially typed | `OrganizationSummary`: `traffic` is typed (`Vec<OrganizationTraffic>`), but `devices`/`tunnels` are declared as plain objects with no properties in the spec, so they are carried as `serde_json::Value` (untyped-by-spec). |
| invoicesGET | GET /invoices | `list_invoices(offset_pos, limit)` | typed | 200 → `Billing` (`invoices: Vec<Invoice>`, `summary: BillingSummary`, `subscription`). The `offsetPos` query param is a **string** per spec (opaque continuation position), unlike the integer `offset` elsewhere; wire name `offsetPos` kept. `Invoice` wire names `payment_method` / `base_currency_code` are snake_case in the spec itself and kept verbatim (`type` is modelled as `kind` with a serde rename). |
| couponsPOST | POST /coupons | `create_coupon(&CouponRequest)` | typed | 201 → `CouponResponse`, the spec's inline response object with the single declared property `name`, modelled as a small typed struct named after the operation per convention. |

Schemas in closure: `Organization`, `OrganizationRequest`, `OrganizationSelectRequest`, `OrganizationSummary`, `OrganizationTraffic`, `Billing`, `BillingSummary`, `Invoice`, `CouponRequest` — all typed. `Error` is handled by the shared `ApiError` transport, as in the other groups.

Untyped items: `OrganizationSummary.devices` and `OrganizationSummary.tunnels` only (plain `type: object` with no declared properties in the golden master → `serde_json::Value`).

## Notifications

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| notificationsGET | GET /notifications | list_notifications | typed | Returns Vec<Notification>; all 8 query params (offset, limit, sortField, sortOrder, filters, org, op, status) sent via push_opt in spec order. Notification declares no required fields in the spec, so all fields are Option. |
| notificationsPUT | PUT /notifications | update_notifications | typed | Body NotificationsPutRequest; org query param; () return (spec 204). |
| notificationsDELETE | DELETE /notifications | delete_notifications | typed | DELETE with a body: NotificationsDeleteRequest { filters: Vec<Filter> }; org query param; () return (spec 204). |
| notificationsIdPUT | PUT /notifications/{id} | update_notification | typed | Body NotificationsIDPutRequest; returns Notification. |
| notificationsConfGET | GET /notificationsConf | get_notifications_conf | untyped-by-spec | Spec declares a free-form object response (no properties) → serde_json::Value. Query: org, account, group. |
| notificationsConfPUT | PUT /notificationsConf | update_notifications_conf | partially typed | Request typed (NotificationsConfPut, with NotificationsConfRules / NotificationSettingsSchema nested). Dual response 202 ApplyJobsResponse / 204 empty → Option<serde_json::Value>: the backend answers the stored configuration document (see Disagreements), which an ApplyJobsResponse could not decode, so the pass-through type is kept deliberately. Empty body → None verified by test. |
| notificationsConfEmailsGET | GET /notificationsConf/emails | list_email_notifications_conf | typed | Returns Vec<EmailNotificationsConf> per spec. Query: org, account, group. See Disagreements. |
| notificationsConfEmailsPUT | PUT /notificationsConf/emails | update_email_notifications_conf | partially typed | Body EmailNotificationsConfPut; () return (spec 204). The spec declares emailsSigning as an untyped array; its item type EmailSigning is typed from the schema example (_id, signedToCritical, signedToWarning, signedToDaily). |
| notificationsConfWebhookGET | GET /notificationsConf/webhooks | get_webhook_notifications_conf | untyped-by-spec | Free-form object response → serde_json::Value. Query: org, account, group. |
| notificationsConfWebhookPUT | PUT /notificationsConf/webhooks | update_webhook_notifications_conf | partially typed | Request typed (WebhookSettingsPut with nested WebhookSettingsPutSettings for webHookSettings); response is a free-form object per spec → serde_json::Value. |
| notificationsConfDefaultGET | GET /notificationsConf/default | get_default_notifications_conf | untyped-by-spec | Free-form object response → serde_json::Value. Query: account only. |
| notificationsConfDefaultPUT | PUT /notificationsConf/default | update_default_notifications_conf | partially typed | Request typed (NotificationsConfDefaultPut, sharing NotificationsConfRules). Dual response 202 ApplyJobsResponse / 204 empty → Option<serde_json::Value> (same reasoning as notificationsConfPUT). Empty body → None verified by test. |

Additional model notes:
- `notificationSettingsSchema` is modelled as NotificationSettingsSchema. Its declared properties do not include `sendWebHook`, but every rule in the configuration schemas' examples carries it, so it is modelled as an optional field.
- `Filter` (required key/op/val) is defined once in models/notifications.rs and shared; the duplicate definitions other groups drafted were removed at integration.
- The spec schemas NotificationsConf, NotificationsDefaultConf and WebhookSettings are not used by any typed operation in this group (their GET operations are free-form), so no models were created for them.

## Jobs, tokens, access tokens

| operationId | METHOD /spec/path | client method | typed / untyped-by-spec / partially typed | notes |
|---|---|---|---|---|
| jobsGET | GET /jobs | `list_jobs(status, offset, limit, filters, ids, org)` | partially typed | `Job` typed; `data` / `result` / `error` / `attempts` are plain objects with no declared properties → `Option<serde_json::Value>`. `status` is a required query param (enum: all/complete/failed/inactive/delayed/active); sent as a plain `&str`. |
| jobsDELETE | DELETE /jobs | `delete_jobs(&JobsDeleteRequest, org)` | typed | DELETE with a JSON body (`JobsDeleteRequest`: `ids: Vec<i64>`, `filters: Vec<Filter>`). Backend ignores the body — see Disagreements. |
| jobsIdGET | GET /jobs/{id} | `get_job(id: i64, org)` | partially typed | Path id is an integer per spec. Returns `Job` (see jobsGET note). |
| jobsIdDELETE | DELETE /jobs/{id} | `delete_job(id: i64, org)` | typed | Path id is an integer per spec. Spec says 204; backend answers 200 — client accepts any 2xx. |
| tokensGET | GET /tokens | `list_tokens(offset, limit, t, org)` | typed | Third query param's wire name is literally `_t` (sent via `push_opt` with name `"_t"`). Returns `Vec<Token>`. |
| tokensPOST | POST /tokens | `create_token(&TokenRequest, org)` | typed | Spec 201 → `Token`. `TokenRequest` carries one field not in the spec schema (`org`) because the backend requires it in the body — see Disagreements. |
| tokensIdGET | GET /tokens/{id} | `get_token(id: &str, org)` | typed | Returns `Token`. |
| tokensIdPUT | PUT /tokens/{id} | `update_token(id: &str, &TokenRequest, org)` | typed | Spec says 201; backend answers 200 — client accepts any 2xx. |
| tokensIdDELETE | DELETE /tokens/{id} | `delete_token(id: &str, org)` | typed | Spec says 204; backend answers 200 — client accepts any 2xx. |
| accesstokensGET | GET /accesstokens | `list_access_tokens(offset, limit, org)` | typed | Returns `Vec<AccessToken>`. |
| accesstokensPOST | POST /accesstokens | `create_access_token(&AccessTokenRequest, org)` | typed | Spec 201 → `AccessToken`. `AccessTokenRequest` required per spec: `accessKeyPermissionTo`, `accessKeyEntity`, `accessKeyRole`. Token value is generated by the backend. |
| accesstokensIdDELETE | DELETE /accesstokens/{id} | `delete_access_token(id: &str, org)` | typed | Spec says 204; backend answers 200 — client accepts any 2xx. |

Models: `Job`, `Filter`, `JobsDeleteRequest`, `Token`, `TokenRequest`,
`AccessToken`, `AccessTokenRequest` (all in
`api-client/src/models/jobs_tokens.rs`). No schema in this group's
closure is fully untyped-by-spec; the untyped parts are the four
plain-object properties of `Job` noted above. The `Error` schema is
handled centrally by `ApiError`, as in the other groups. Spec-internal
note: the `Job` example shows `state: 5` and `progress: 1` (numbers)
while the declared property types are strings; the client follows the
declared types (`String`).

## Disagreements (golden master vs Rust backend)

The golden master is the contract of record, but several of
the Rust backend's handlers diverge from it (some are stubs —
see BE-04). The client was checked against both. Status-code
divergences that cannot affect decoding (204 vs 200-with-empty-
body and similar) are noted in the per-group lists but are
benign: the transport accepts any 2xx and treats an empty body
as `null`.

### Devices

1. **GET /devices/{id} response shape** — spec declares `[Device]` (array); backend `resources::get_device` returns the single device document. Client implements `-> Device`.
2. **POST /devices/{id}/apply response** — spec declares 202 `ApplyJobsResponse`; backend `resources::apply_device` takes no request body and returns 200 with the updated device document. Client implements `-> Device` (the `DeviceCommand` body is still sent, and ignored).
3. **GET /devices/latestVersions response shape** — spec declares `DeviceLatestVersion` (`{versions: DeviceVersion, versionDeadLite}`); backend `generic::latest_versions` returns the flat map `{agent, device, router}` with no wrapper/deadline. The model's deserializer accepts both.
4. **GET /devices/{id}/recoveryInfo field name** — spec `DeviceRecoveryInfo.token`; backend `generic::device_recovery_info` returns `deviceToken`. Model accepts both names.
5. **GET /devices/{id}/status response shape** — spec `DeviceStatus {sync, connection, isApproved}` (all required); backend `generic::device_status` returns `{isConnected, state, running}`. Model carries both shapes, all optional.
6. **PUT /devices/{id}/coords response** — spec declares `CoordsConfigs`; backend `generic::update_device_coords` returns the full updated device document. `CoordsConfigs` still parses (its `coords` field is extracted). Backend also ignores the spec-required `org` query parameter.
7. **PUT /devices/{id}/hardware response** — spec declares inline `{jobId, message}`; backend `generic::update_device_hardware` merges the body into the device document and returns the full document. Response fields are optional and come back `None` against this backend.
8. **GET /devices/{id}/configuration response** — spec declares `DeviceConfiguration {error, deviceStatus, configuration}`; backend `generic::get_device_configuration` returns the device's stored `lastAppliedConfig` document (or `{}`). Model fields are all optional.
9. **GET /devices/{id}/cpu-optimization response** — spec declares `CpuOptimization`; backend `generic::get_device_cpu_optimization` returns the stored `cpuOptimization` payload value or `{"enabled": false}`. Model fields are all optional and the backend's `enabled` flag is kept.
10. **POST /devices/{id}/send response** — spec declares the full `DeviceSendResponse` envelope (`router-cfg-hash`, `message`, `ok`, `entity`); backend `generic::send_device_job`/`forward_job` returns only the inner `message` payload of the device's reply. Envelope fields come back `None` against this backend.
11. **POST /devices/upgdSched and /devices/{id}/upgdSched status** — spec declares 201; backend handlers answer 202 with an empty object `{}`. Client returns the body as `Value` either way.
12. **DELETE /devices and DELETE /devices/{id} status** — spec declares 204 No Content; backend handlers answer 200 with an empty body. Client returns `()` either way.
13. **ApplyJobsResponse.ids element type** — spec declares integer[]; backend `generic::apply_devices_bulk` returns the recorded job ids, which are strings. Model accepts both, normalized to strings. The backend response also carries an `errorCodes` array that the spec schema does not declare (kept on the model).
14. **Query parameters ignored by the backend** — `org` (all operations), `allowOverlapping` (PUT /devices/{id}) and `removeVrrp` (DELETE /devices/{id}) are declared by the spec but not read by any backend handler (device visibility is resolved through the caller's account/default organization). The client still sends them for spec compatibility.

15. **`Interface.gateway6` extension beyond the golden master**
    (finding F57, maintainer decision 2026-12-24, option A):
    the golden master's `Interface` schema declares a single
    `gateway` and no IPv6 next hop, and neither does the
    original agent or management UI, so IPv6 DIA multilink
    steering cannot be expressed in the original shape. The
    backend therefore accepts an optional `gateway6` (bare
    IPv6 literal, link-local allowed, no prefix/zone) on a
    WAN interface that carries a valid `addr6`, validated at
    device save (`PUT /devices/{id}`) and again at apply
    generation; `addr6` without `gateway6` remains valid.
    The api-client `Interface` model carries the field as an
    optional that is omitted when unset, so existing
    documents and clients are byte-shape unaffected. The
    device document operations are free-form (not
    shape-compared), so this divergence is recorded here
    rather than in `backend/openapi-deviations.yaml`, whose
    entries must each match a compared divergence.

### Device sub-resources: static routes, DHCP, routing, interfaces, logs, BGP

- **Write operations return the whole device, not the sub-resource** (`backend/src/generic.rs`, `save_device` → `device_response`): POST/PATCH static routes, POST/PUT/PATCH/DELETE DHCP and PUT OSPF all persist the device document and answer `200` with the full updated device payload (`_id`, `name`, `org`, …), where the spec declares `201 StaticRoute` (create route), `202 Dhcp` (DHCP create/update/patch), `200/202 OspfConfigs`, `204` no-content (DELETE static route) and `202` no-content (DELETE DHCP). The client keeps the spec's signatures and declared response types per the BE-02 task definition; against this backend the returned structs therefore parse tolerantly (all fields optional) and typically come back empty of sub-resource fields, while the `()` deletes work as declared. GET endpoints match the spec.
- **PATCH /devices/{id}/dhcp/{dhcpId} body**: the spec declares no request body, and the client sends none (per the BE-02 signature). The backend handler (`patch_dhcp`) nevertheless extracts a JSON body (`Json<Value>`) and merges it into the stored entry, so against this backend a body-less PATCH is rejected by the extractor rather than performing the spec's body-less re-apply.
- **GET /devices/{id}/traces response shape** (`device_traces`): the spec's `DevicePacketTraces` declares the lines under `logs` and `deviceStatus` as a `DeviceStatus` object (`sync`/`connection`/`isApproved`). The backend sends the lines under `traces` and `deviceStatus` as a plain string (`"connected"`/`"disconnected"`). The client models the backend shape and accepts `logs` as an alias.
- **POST interface action, `reset` branch** (`device_interface_action`): the spec declares `200 InterfaceOperationResponse` (`error`, `deviceStatus`). For LTE `reset` the backend originally answered `202` with `{"method": "reset-lte", "data": {"device", "org", "shouldUpdateTunnel"}}`; since patch 29 (BE-04) it queues the job like the fork and answers the spec's `200` with `{"deviceStatus": "connected", "error": null}` (the `method`/`data` object now lives on the recorded job, as in the fork). `InterfaceOperationResponse` models those extra fields as optional so both shapes parse. The `pin` branch returns the spec shape as well.
- **Interface status / BGP status payloads**: the backend returns the agent's cached or live message verbatim as `status` (for BGP it may also be `null` from an empty cache). The spec's inline BGP shape (`time`, `neighbors`) and the `LteStatus`/`WifiStatus` oneOf are therefore not guaranteed; both `status` fields are kept as `serde_json::Value` (partially typed).

### Statistics, tunnels, peers

Backend checked: `backend/src/app.rs` routes and `backend/src/generic.rs` handlers
(`list_coll` / `create_coll` / `update_coll` / `delete_coll` / `singleton_put`,
`devices_statistics`, `device_health`). Where the task's required client
signatures already fixed the spec behaviour, the client follows the signature
and the divergence is recorded here.

- **DELETE /peers/{id} request body**: the spec declares a `Peer` request
  body; the backend handler `delete_peer` takes no `Json` extractor, so any
  body sent is ignored. The client sends the body as the spec (and the
  required signature) declares; this is harmless against the backend.
- **DELETE /peers/{id} status**: spec declares 204 no-content; the backend's
  `delete_coll` answers 200 with an empty body. The client returns `()` and
  accepts either.
- **DELETE /tunnels/{tunnelId} response body**: spec declares 200 with a
  `Tunnel` body; the backend's `delete_coll` answers 200 with an *empty*
  body. Resolved at integration: the method returns `Option<Tunnel>` — the
  golden master's global note ("an empty 2xx body must be treated as
  null") covers exactly this case, so a spec-shaped body yields
  `Some(tunnel)` and the backend's empty body yields `None`.
- **PUT /peers/{id} response**: spec declares `PeersIdPUTResponse`
  (`updatedPeer` + `reconstructedTunnels`); the backend's `update_coll`
  answers the merged peer document directly, with no wrapper. The client
  implements the spec type.
- **PUT /tunnels/notifications response**: spec declares 202
  `ApplyJobsResponse` or 204 empty; the backend's `singleton_put` answers
  200 with the stored notifications document. That document decodes into the
  client's `Option<serde_json::Value>` as `Some(<document>)`.
- **GET /devices/statistics response shape**: spec declares an array of
  `DeviceStatistics`; the backend answers a single summary object
  (`{total, connected, approved, notApproved}`). The client implements the
  spec type (`Vec<DeviceStatistics>`).
- **GET /devices/{id}/health response shape**: spec declares an array of
  `DeviceHealth`; the backend answers a single object
  (`{status, isConnected, …}`). Untyped (`Vec<serde_json::Value>`) either
  way; against this backend the array decode would fail, same caveat as
  above.

### MultiLink and firewall policies

- DELETE status: the golden master declares `204 no-content` for both DELETE operations; the backend (`backend/src/generic.rs`, `delete_coll`) answers `200` with an empty body. No client change needed — the transport decodes an empty success body as `null`, so both 200 and 204 work; the client implements the spec contract.
- `/meta` body: the golden master declares an array of `MLPolicyMetaData` / `FirewallPolicyMetaData`. The backend originally answered an empty object `{}`; since patch 29 (BE-04) it implements the fork's meta view — one entry per policy with the device install counts — and the client's spec-typed `Vec<…MetaData>` decodes it. Two fork-faithful edges remain: firewall entries also carry the policy's `rules` (the fork sends them; the schema does not declare them; serde ignores the extra field), and a policy stored without a `description` is emitted without one, exactly as the fork projects it, so the client's required `description` field would fail on such a document — against the fork as well.
- `/list` body: the golden master declares summary arrays (`MLPolicyList` / `FirewallPolicyList`, `_id` + `name` only); the backend's list-view handler returns the full policy documents. The client models the spec's summary types; full documents still decode into them because extra fields are ignored and `_id`/`name` are present.
- Query parameters: the backend's generic policy handlers do not read `offset`/`limit`/`org` (organization scope is resolved from the caller's session). The client sends them exactly as the golden master declares.

### QoS policies

- **DELETE status**: spec declares `204 no-content`; the backend's
  generic `delete_coll` answers **200 with an empty body**. No client
  change needed (empty 2xx bodies decode as `null` → `()`), recorded
  here only.
- **`/qosPolicies/meta` response shape**: spec declares
  `[QOSPolicyMetaData]`; the backend's policy-family `meta` handler
  originally answered an **empty object `{}`**, and since patch 29
  (BE-04) it implements the fork's meta view (per-policy entries
  with device install counts, including the fork's
  interface-reference matching for this family), so the client's
  spec-typed `Vec<QOSPolicyMetaData>` now decodes against this
  backend as it does against the fork.
- **`/qosPolicies/list` response shape**: spec declares entries of
  `_id` + `name` only (`QOSPolicyList`); the backend's `list_view`
  returns the **same full documents** as `GET /qosPolicies`. The
  client model tolerates the extra fields, so both shapes parse.
- **`QosPolicyRequest.rules`**: the spec lists `rules` in
  `required`, but declares **no `rules` property** and its example
  omits it; the backend stores the request body verbatim and does
  not enforce it. `rules` is therefore not modelled; `name` is the
  only required field of `QosPolicyRequest`.
- **Query params ignored by the backend**: the backend's generic
  policy handlers take no query parameters at all — `offset`,
  `limit`, and `org` are accepted but ignored (scope comes from the
  caller's default organization). The client still sends them per
  spec, matching the fork's API.
- **PUT status**: spec declares both `201` and `200` for
  `qosPoliciesIdPUT`; the backend answers `200`. The client accepts
  any 2xx, so both work.

### Path labels, link monitors, VRRP

- **POST /vrrp and PUT /vrrp/{id} response shape**: the spec declares an
  inline wrapper object `{vrrpGroup, metadata}`; the backend
  (`generic.rs` `create_coll`/`update_coll`) answers with the bare stored
  document (201 on create, 200 on update) including `_id`/`org`, with no
  wrapper and no metadata. The client implements the spec's wrapper as
  `VrrpGroupResponse` (both fields optional, as the inline object declares
  no `required` list), so a backend-shaped bare document still parses —
  into empty fields — but does not surface the group. Flagged for the
  parent: if the backend is authoritative here, these two methods should
  return `VrrpGroup` instead.
- **POST vs PUT `vrrpGroup` type (spec-internal)**: POST types `vrrpGroup`
  as `VrrpGroupListItem`, PUT as `VrrpGroup`. The shared
  `VrrpGroupResponse` uses `VrrpGroup` (all fields optional, so the POST
  list-item shape parses tolerantly; list-item-only device fields such as
  `name`/`jobStatus` are dropped).
- **DELETE status code**: the spec declares 204 No Content for all three
  DELETEs; the backend (`delete_coll`) answers 200 with an empty body.
  The client decodes any empty 2xx body as `()`, so it works with both.
- **GET /vrrp/status shape**: the spec's `VrrpStatus` items carry `name`,
  `virtualIp`, `virtualRouterId` and per-device `status{state, time,
  adjusted_priority}`; the backend keeps no VRRP runtime and answers only
  `[{_id, state}]` (a top-level `state` string the spec does not declare).
  The client models the spec shape; backend answers parse with all other
  fields `None`.
- **GET /vrrp/deviceVrrpInterfaces**: the spec requires `virtualIp` and
  returns `[VrrpDeviceInterfacesResponse]`; the backend ignores all query
  parameters and answers with the flattened `interfaces` arrays of the
  stored VRRP documents. The client implements the spec.
- **Query parameters on the generic collections**: the backend handlers
  for `/pathlabels`, `/linkmonitors` and `/vrrp` take no query extractor
  at all — `offset`/`limit` are not applied and `org`/`deviceId` do not
  filter; the scope is the caller's default organization. The client
  still sends the parameters exactly as the spec declares them.
- **`_id` on VRRP documents**: `VrrpGroup` and `VrrpGroupListItem` declare
  no `_id` property, but backend documents always carry one (plus `org`).
  Both models carry an optional `id` (`_id`) read-back field, omitted when
  serializing a request; `org` is not modelled.
- **`PathLabelRequest.type` (spec-internal)**: the schema's `required`
  list names `type`, but no `type` property is declared and the example
  omits it. Modelled as an optional `label_type` field (wire name `type`),
  omitted when unset.
- **`VrrpDeviceInterfacesResponse.interfaces` (spec-internal)**: declared
  as an object with typed `additionalProperties`, but the schema's example
  shows an array of interface objects. Modelled per the declared schema
  (a map keyed by interface name, values `VrrpDeviceInterface`).

### Applications and app identifications

1. **GET /appidentifications response schema is malformed in the spec** (required entry): the golden master declares `type: object` with an `items` key instead of an array schema. The backend handler (`list_appidentifications` → `list_coll` in `backend/src/generic.rs`) returns a plain JSON array of identification documents. Implemented per the backend: `Vec<AppIdentification>`.
2. **GET /appidentifications/installed**: the spec declares the `InstalledAppIdentifications` object (`totalNotUpdated` + `devices`), but the backend handler (`list_appid_installed`) is a stub that always answers a bare empty JSON array `[]` ("no runtime state is kept"). The client follows the spec type (`InstalledAppIdentifications`) as assigned for this group; a response from this backend stub will not decode into it. Recorded here as an unresolved spec-vs-backend disagreement.
3. **POST /appstore/purchase/{id} status code**: spec declares 200, backend answers 201 Created. No client impact (any 2xx is success).
4. **DELETE responses**: spec declares 204 for the two DELETE operations; the backend's generic delete answers 200 with an empty body. No client impact.
5. **PUT /appidentifications/imported/{id}/reset body**: spec requires an `AppIdentification` body; the backend ignores the body entirely and only sets `modified: false`. The client sends the body per spec.
6. Otherwise: none.

### Members and accounts

- `GET /members/{id}`: the golden master declares the 200
  response as `[Member]` (an array). The backend handler
  (`backend/src/generic.rs`, `get_member`) returns a single
  member object. Implemented per the backend:
  `get_member(id) -> Member`.
- `GET /members/options/{type}`: the golden master declares
  the 200 response as `[Member]`. The backend handler
  (`member_options`) originally returned static option lists
  of `{"value", "label"}` objects; since patch 29 (BE-04) it
  computes the fork's `{id, value}` lists (the caller's
  account for `account`, the visible organizations / their
  distinct groups for `organization` / `group`), which still
  share no fields with `Member`. Implemented per the backend:
  `get_member_options(member_type) ->
  Vec<serde_json::Value>` (untyped).
- `GET /members/{id}/resetMfa`: the golden master declares
  204 no-content. The backend handler (`reset_member_mfa`)
  answers 200 with an empty JSON object `{}`. No client-visible
  difference: the method returns `()` either way.
- `DELETE /members/{id}`: the golden master declares 204
  no-content. The backend handler
  (`backend/src/resources.rs`, `delete_member`) answers 200
  with an empty body. No client-visible difference: the method
  returns `()` either way.
- `GET /accounts/{id}/subscription-status`: the golden master
  declares the 200 response as `Account`. The backend handler
  (`account_subscription_status`) answers with only
  `{"isSubscriptionValid": <bool>}`. Implemented per the
  prescribed signature (`-> Account`); the model tolerates the
  partial document because all `Account` fields are optional.

### Organizations, invoices, coupons

Backend sources: `backend/src/resources.rs` (organizations), `backend/src/generic.rs` (`list_invoices`, `create_coupon` via the generic collection helpers), `backend/src/app.rs` (routes). Where the backend and the golden master disagree, the backend behaviour is implemented and recorded here.

- **`OrganizationRequest.encryptionMethod` required (spec) vs not required / not stored (backend).** The spec lists `name`, `group` and `encryptionMethod` as required. The backend's `CreateOrgBody` deserializes only `name` and `group` (both required) and stores only those two fields on creation; `PUT` merges the request body generically. Implemented per backend: `name`/`group` are plain, `encryption_method` is `Option<String>`.
- **`OrganizationSelectRequest.org` optional (spec) vs required (backend).** The spec declares no `required` list, but the backend's `SelectOrgBody` has a non-optional `org: String` (a missing `org` fails deserialization). Implemented per backend: `org` is plain `String`.
- **`DELETE /organizations/{id}` status: 204 (spec) vs 200 empty body (backend).** `delete_organization` returns `StatusCode::OK` with no body. The client returns `()` and the transport decodes an empty body as `null`, so both 200 and 204 succeed; no client change needed beyond noting it.
- **`GET /organizations/summary` response has no `_id` (backend) vs `_id` declared (spec).** The backend's summary handler answers only `{devices, tunnels, traffic: []}` and ignores the `org` query parameter (no query extractor). `OrganizationSummary.id` is therefore `Option<String>`; the client still sends `org` per spec.
- **`GET /invoices` response shape and parameters (spec vs backend).** The spec declares a `Billing` object; the backend's `list_invoices` is the generic collection lister and answers a bare JSON array of invoice documents, ignoring `offsetPos`/`limit` (no query extractor). The client follows the task contract / spec — it sends `offsetPos`/`limit` and parses `Billing` — so against this backend the array answer will not decode as `Billing`; recorded here as a known backend approximation (generic-lister) rather than silently changing the specified return type.
- **`POST /coupons` response shape.** The spec declares only `{name}`; the backend's generic creator answers 201 with the full stored document (including `_id` and every request field). `CouponResponse` models the declared `name` only; extra fields are ignored, so both shapes parse.
- **`GET /organizations` pagination.** The backend's `list_organizations` takes no query extractor and ignores `offset`/`limit`, returning all of the account's organizations. The client still sends the parameters per spec; harmless against this backend.
- **`Organization.vxlanPort`** is a string in the spec (its example shows `4789`); the model keeps `String`, matching the spec. No backend disagreement (the backend stores organization payload fields verbatim on update).

### Notifications

Backend is implemented as generic document handlers (backend/src/generic.rs, routes in backend/src/app.rs); where it differs from the golden master, the client keeps the spec's signatures and stays wire-compatible (bodies the backend returns are either parsed or discarded via serde_json::Value):

- PUT /notifications: spec declares 204 no-content; the backend answers 200 with the full updated notification list. Client returns () and discards the body, so it works with both.
- DELETE /notifications: spec declares 204 no-content; the backend answers 200 with an empty body. The backend handler takes no body extractor and ignores the filters — it deletes all of the organization's notifications regardless of the request body. Client still sends the typed body per spec.
- GET /notifications: the backend handler accepts no query extractor, so offset/limit/sortField/sortOrder/filters/org/op/status are ignored (scope comes from the caller's token). Client still sends them per spec.
- PUT /notificationsConf and PUT /notificationsConf/default: spec declares 202 ApplyJobsResponse or 204 empty; the backend (singleton_put) answers 200 with the stored configuration document as JSON. The client's Option<serde_json::Value> return surfaces this as Some(document); it is kept deliberately, since the spec's ApplyJobsResponse could not decode the document the backend actually returns.
- GET /notificationsConf/emails: spec declares [EmailNotificationsConf]; the backend returns the raw `emails` field of the notificationsConf document ({} when unset), not an array of EmailNotificationsConf documents. Client follows the spec.
- PUT /notificationsConf/emails: spec declares 204 no-content; the backend answers 200 with the stored `emails` field value. Client returns () and discards the body.
- GET /notificationsConf/webhooks: spec and backend both effectively free-form; the backend returns the raw `webhooks` field of the notificationsConf document ({} when unset).
- PUT /notificationsConf/webhooks: backend answers 200 with the stored `webhooks` field value; compatible with the spec's free-form 200 response.

### Jobs, tokens, access tokens

Backend references: `backend/src/app.rs` (routes),
`backend/src/generic.rs` (`list_jobs`, `get_job`, `delete_job`,
`clear_jobs`, `get_token`, `update_token`, accesstoken handlers),
`backend/src/resources.rs` (`list_tokens`, `create_token`,
`delete_token`). Where the backend and the golden master disagree,
the client implements the backend, except for the job-id typing
(first item), where the operation contract fixes the spec's integer
ids.

- **Job ids: spec integer vs backend string ids (spec followed).**
  The golden master declares `Job._id` and the `/jobs/{id}` path
  parameter as integers, and the client follows that (`i64`,
  `Option<i64>`). The backend treats job ids as opaque strings
  (`Path<String>` in `get_job` / `delete_job`) and its own job
  documents carry generated 24-hex string ids (`record_job` /
  `doc_json` insert `_id` as a string) with payloads of
  `{device, method, status}` rather than the spec's `Job` fields.
  Consequence: job documents produced by this backend do not parse
  into the typed `Job` model (`_id` is a string, not an integer).
- **POST /tokens body: backend requires `name` and `org`.** The
  spec's `TokenRequest` has only optional `name` / `description` /
  `server` and no `org` property. The backend's `CreateTokenBody`
  requires `name: String` and `org: String` and rejects the request
  (422) when either is missing; it derives the token's `server`
  claim from its own configuration and does not read `description`
  or `server`. Implemented per backend: `TokenRequest` gains an
  optional `org` field (documented in the model) so callers can
  satisfy the backend; the spec fields keep their spec optionality.
- **DELETE /jobs body ignored by the backend.** The spec selects
  jobs via `JobsDeleteRequest` (`ids` / `filters`) and answers
  204. The backend's `clear_jobs` has no body extractor at all: it
  deletes *all* job documents of the caller's default organization
  and answers 200. The client still sends the body per spec (and
  accepts any 2xx), but against this backend the selectors have no
  effect.
- **DELETE / PUT success codes.** Spec: 204 for `DELETE
  /tokens/{id}`, `DELETE /accesstokens/{id}`, `DELETE /jobs/{id}`
  and 201 for `PUT /tokens/{id}`. Backend: 200 (empty body) for
  all of these (`resources::delete_token`, `generic::delete_coll`,
  `generic::update_token`). The client accepts any 2xx, so both
  behaviours work.
- **List query parameters ignored by the backend.** The backend's
  `list_jobs`, `list_tokens` and `list_access_tokens` handlers take
  no query extractor: `status`, `offset`, `limit`, `filters`,
  `ids`, `_t` and `org` are all ignored and the full in-scope
  collection is returned. The client sends the parameters per spec
  regardless.
- **PUT /tokens/{id} update scope.** The backend's `update_token`
  applies `name` explicitly and shallow-merges the remaining body
  fields into the stored token document (never `_id` / `org`);
  consistent with sending the full `TokenRequest`.
