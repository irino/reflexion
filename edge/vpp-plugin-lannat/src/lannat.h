/* SPDX-License-Identifier: AGPL-3.0-or-later */
/*
 * lannat.h - shared state for the reflexion-lannat plugin.
 *
 * The plugin implements flexiWAN's LAN NAT semantics
 * (prefix-to-prefix 1:1 SNAT/SDNAT for overlapping LAN
 * subnets) as its own feature node on the ip4-unicast arc.
 * See reflexion_lannat.api for why the fork's encoding
 * (ACL-plugin rules carrying a user_value action index
 * into the fork's nat44) is not reproducible on the
 * pinned upstream VPP, and what this plugin carries
 * instead: the same action/match separation, with the
 * match prefixes held by the plugin itself.
 */

#ifndef included_reflexion_lannat_h
#define included_reflexion_lannat_h

#include <vlib/vlib.h>
#include <vnet/vnet.h>
#include <vnet/ip/ip.h>

/* One IPv4 prefix, host-side form. */
typedef struct
{
  ip4_address_t address;
  u8 len;
} lannat_prefix_t;

/* One translation action (see the .api file). */
typedef struct
{
  u8 has_src;
  u8 has_dst;
  lannat_prefix_t nat_src;
  lannat_prefix_t nat_dst;
} lannat_action_t;

/* One match entry, bound to an action by index. */
typedef struct
{
  lannat_prefix_t src;
  lannat_prefix_t dst;
  u32 action_index;
} lannat_match_t;

/* One DSCP-mark rule (see the .api file, F41). */
typedef struct
{
  u8 dst_form;
  lannat_prefix_t prefix;
  u8 proto; /* 0 = any */
  u8 has_ports;
  u16 port_first;
  u16 port_last;
  u8 dscp;
} dscp_mark_rule_t;

/* Per-interface state, indexed by sw_if_index. */
typedef struct
{
  lannat_match_t *input_matches;  /* vec */
  lannat_match_t *output_matches; /* vec */
  dscp_mark_rule_t *mark_rules;  /* vec */
  /* The reflexion-dscp-mark feature enable, tracked
     for the same no-dedupe reason as feature_enabled
     below. */
  u8 mark_feature_enabled;
  /* The reflexion-local-control feature enable (F46),
     tracked for the same no-dedupe reason. */
  u8 local_control_feature_enabled;
  /* The ip4-unicast feature is enabled on this
     interface. VPP does not dedupe feature enables:
     enabling twice puts the node on the arc twice
     (one packet traverses it twice) and a single
     disable removes only one entry, leaving the
     feature enabled with empty match lists (F26/F27).
     The plugin therefore tracks the enable itself and
     calls vnet_feature_enable_disable only on the
     transitions. */
  u8 feature_enabled;
} lannat_iface_t;

typedef struct
{
  lannat_action_t *actions; /* vec: the global actions array */
  lannat_iface_t *ifaces;   /* vec, indexed by sw_if_index */
  u16 msg_id_base;
  vlib_main_t *vlib_main;
  vnet_main_t *vnet_main;
} lannat_main_t;

extern lannat_main_t lannat_main;
extern vlib_node_registration_t reflexion_lannat_node;
extern vlib_node_registration_t reflexion_dscp_mark_node;
extern vlib_node_registration_t reflexion_local_control_node;

/* The interface record for sw_if_index, grown on demand. */
static_always_inline lannat_iface_t *
lannat_iface_get (lannat_main_t *lm, u32 sw_if_index)
{
  vec_validate (lm->ifaces, sw_if_index);
  return &lm->ifaces[sw_if_index];
}

#endif /* included_reflexion_lannat_h */
