/* SPDX-License-Identifier: AGPL-3.0-or-later */
/*
 * shim.c - the C side of the reflexion-fwabf plugin (D3).
 *
 * The vpp-plugin crate's bindgen surface covers vlib (and the
 * vnet feature machinery), but not the FIB, the DPO stack or
 * the ACL plugin's exported methods, which the forwarding
 * path needs. This file wraps exactly those pieces - all of
 * them standard C-plugin idioms - behind a small plain-C ABI
 * that src/shim.rs declares. It is compiled by build.rs with
 * the same header include path as the vpp-plugin crate's own
 * wrapper (the CFLAGS environment variable, or the system
 * include path for an installed VPP).
 *
 * Everything here runs either on the control plane (link DPO
 * construction, ACL lookup-context management: CLI/API
 * handlers, main thread) or as leaf calls from the data path
 * (ACL match, FIB lookup, interface state, buffer adj set);
 * none of it calls back into Rust.
 */

#include <string.h>

#include <vlib/vlib.h>
#include <vlib/unix/plugin.h>
#include <vnet/vnet.h>
#include <vnet/interface_funcs.h>
#include <vnet/fib/fib_table.h>
#include <vnet/fib/fib_entry.h>
#include <vnet/fib/fib_path_list.h>
#include <vnet/fib/ip4_fib.h>
#include <vnet/fib/ip6_fib.h>
#include <vnet/dpo/dpo.h>
#include <vnet/dpo/load_balance.h>
#include <vnet/adj/adj.h>
#include <vpp_plugins/acl/exported_types.h>

/* ------------------------------------------------------------------ */
/* ACL plugin exports (design section 3 step 1)                        */
/* ------------------------------------------------------------------ */

static acl_plugin_methods_t acl_methods;
static int acl_ready = 0;
static u32 acl_user_id = ~0;

/*
 * Fill the ACL plugin method table and register as a user
 * module. Returns 0 on success, -1 when the ACL plugin is
 * not loaded (yet); the caller retries on later control-plane
 * operations and treats ACL-carrying policies as
 * non-matching until this succeeds.
 */
int
fwabf_acl_init (void)
{
  acl_plugin_methods_vtable_init_fn_t f;
  clib_error_t *e;

  if (acl_ready)
    return 0;

  f = (acl_plugin_methods_vtable_init_fn_t)
    vlib_get_plugin_symbol ("acl_plugin.so",
			    "acl_plugin_methods_vtable_init");
  if (f == NULL)
    return -1;

  memset (&acl_methods, 0, sizeof (acl_methods));
  e = f (&acl_methods);
  if (e != NULL)
    {
      clib_error_free (e);
      return -1;
    }

  acl_user_id = acl_methods.register_user_module ("reflexion-fwabf",
						  "policy", "acl");
  acl_ready = 1;
  return 0;
}

/* Allocate a lookup context for one policy. 0 ok, -1 fail. */
int
fwabf_acl_get_context (u32 policy_id, u32 *lc_index)
{
  int lc;

  if (!acl_ready)
    return -1;
  lc = acl_methods.get_lookup_context_index (acl_user_id, policy_id, 0);
  if (lc < 0)
    return -1;
  *lc_index = (u32) lc;
  return 0;
}

void
fwabf_acl_put_context (u32 lc_index)
{
  if (acl_ready)
    acl_methods.put_lookup_context_index (lc_index);
}

/* Point a context's ACL vector at a single ACL. 0 ok. */
int
fwabf_acl_set_vec (u32 lc_index, u32 acl_index)
{
  u32 *vec = 0;
  int rv;

  if (!acl_ready)
    return -1;
  vec_add1 (vec, acl_index);
  rv = acl_methods.set_acl_vec_for_context (lc_index, vec);
  vec_free (vec);
  return rv;
}

/*
 * Match one packet against a context's ACLs. The buffer's
 * current data must point at the IP header of the packet's
 * family (true on the ip4-unicast and ip6-unicast feature
 * arcs); is_ip6 selects the family's 5-tuple extraction, so
 * one lookup context classifies both families - the ACL
 * itself holds rules of both families and the match only
 * ever compares same-family fields. Returns the
 * match_5tuple result (1 = a rule matched, with *action
 * set to the rule action: 0 deny, 1 permit, 2 reflect),
 * 0 = no match.
 */
int
fwabf_acl_match (u32 lc_index, vlib_buffer_t *b, int is_ip6, u32 *action)
{
  fa_5tuple_opaque_t tuple;
  u32 acl_pos = 0, acl_match = 0, rule_match = 0, trace_bitmap = 0;
  u8 act = 0;
  int rv;

  if (!acl_ready)
    return 0;
  memset (&tuple, 0, sizeof (tuple));
  acl_methods.fill_5tuple (lc_index, b, is_ip6, 1 /* is_input */ ,
			   0 /* is_l2_path */ , &tuple);
  rv = acl_methods.match_5tuple (lc_index, &tuple, is_ip6,
				 &act, &acl_pos, &acl_match, &rule_match,
				 &trace_bitmap);
  *action = act;
  return rv;
}

/* ------------------------------------------------------------------ */
/* FIB lookup for the default-route gate (design section 3 step 2)     */
/* ------------------------------------------------------------------ */

/*
 * Walk a forwarding chain to the first adjacency and report
 * its egress interface in *egress (left ~0 when the chain
 * does not end in an adjacency - receive/drop/lookup DPOs).
 */
static void
fwabf_walk_to_adjacency (dpo_id_t dpo, u32 *egress)
{
  int depth;

  for (depth = 0; depth < 8; depth++)
    {
      switch (dpo.dpoi_type)
	{
	case DPO_ADJACENCY:
	case DPO_ADJACENCY_GLEAN:
	case DPO_ADJACENCY_MIDCHAIN:
	case DPO_ADJACENCY_INCOMPLETE:
	  *egress = adj_get_sw_if_index (dpo.dpoi_index);
	  return;
	case DPO_LOAD_BALANCE:
	  {
	    const dpo_id_t *bucket =
	      load_balance_get_bucket (dpo.dpoi_index, 0);
	    if (bucket == NULL)
	      return;
	    dpo = *bucket;
	    break;
	  }
	default:
	  return;
	}
    }
}

/*
 * Look up dst (4 bytes, network order) in the IPv4 FIB of
 * rx_sw_if_index's table. On success returns 0 and sets
 * *is_default (the best-match entry is the default route)
 * and *egress (the sw_if_index of the first adjacency the
 * entry's forwarding chain resolves to, or ~0 when the chain
 * does not end in an adjacency). Returns -1 when the table
 * has no entry at all.
 */
int
fwabf_fib_lookup (u32 rx_sw_if_index, const u8 *dst, int *is_default,
		  u32 *egress)
{
  fib_prefix_t pfx;
  fib_node_index_t fei;
  const fib_prefix_t *epfx;
  dpo_id_t dpo = DPO_INVALID;
  u32 fib_index;

  *is_default = 0;
  *egress = ~0;

  fib_index = ip4_fib_table_get_index_for_sw_if_index (rx_sw_if_index);

  memset (&pfx, 0, sizeof (pfx));
  pfx.fp_proto = FIB_PROTOCOL_IP4;
  pfx.fp_len = 32;
  clib_memcpy (&pfx.fp_addr.ip4, dst, sizeof (pfx.fp_addr.ip4));

  fei = fib_table_lookup (fib_index, &pfx);
  if (fei == FIB_NODE_INDEX_INVALID)
    return -1;

  epfx = fib_entry_get_prefix (fei);
  *is_default = (epfx->fp_len == 0);

  fib_entry_contribute_forwarding (fei, FIB_FORW_CHAIN_TYPE_UNICAST_IP4,
				   &dpo);
  fwabf_walk_to_adjacency (dpo, egress);
  return 0;
}

/*
 * The IPv6 twin of fwabf_fib_lookup: dst is 16 bytes in
 * network order, looked up in the IPv6 FIB of
 * rx_sw_if_index's table.
 */
int
fwabf_fib6_lookup (u32 rx_sw_if_index, const u8 *dst, int *is_default,
		   u32 *egress)
{
  fib_prefix_t pfx;
  fib_node_index_t fei;
  const fib_prefix_t *epfx;
  dpo_id_t dpo = DPO_INVALID;
  u32 fib_index;

  *is_default = 0;
  *egress = ~0;

  fib_index = ip6_fib_table_get_index_for_sw_if_index (rx_sw_if_index);

  memset (&pfx, 0, sizeof (pfx));
  pfx.fp_proto = FIB_PROTOCOL_IP6;
  pfx.fp_len = 128;
  clib_memcpy (&pfx.fp_addr.ip6, dst, sizeof (pfx.fp_addr.ip6));

  fei = fib_table_lookup (fib_index, &pfx);
  if (fei == FIB_NODE_INDEX_INVALID)
    return -1;

  epfx = fib_entry_get_prefix (fei);
  *is_default = (epfx->fp_len == 0);

  fib_entry_contribute_forwarding (fei, FIB_FORW_CHAIN_TYPE_UNICAST_IP6,
				   &dpo);
  fwabf_walk_to_adjacency (dpo, egress);
  return 0;
}

/* ------------------------------------------------------------------ */
/* Interface state (feeds ml-core's usable check)                      */
/* ------------------------------------------------------------------ */

void
fwabf_if_state (u32 sw_if_index, int *admin_up, int *link_up)
{
  vnet_main_t *vnm = vnet_get_main ();
  vnet_sw_interface_t *sw;
  vnet_hw_interface_t *hw;

  *admin_up = 0;
  *link_up = 0;
  if (sw_if_index >= vec_len (vnm->interface_main.sw_interfaces))
    return;
  sw = vnet_get_sw_interface (vnm, sw_if_index);
  hw = vnet_get_sup_hw_interface (vnm, sw_if_index);
  *admin_up = (sw->flags & VNET_SW_INTERFACE_FLAG_ADMIN_UP) != 0;
  *link_up = (hw != NULL && (hw->flags & VNET_HW_INTERFACE_FLAG_LINK_UP) != 0);
}

/* ------------------------------------------------------------------ */
/* Per-link forwarding DPO (design section 4)                          */
/* ------------------------------------------------------------------ */

/*
 * One entry per programmed link: the shared path list built
 * from the link's (next hop, interface), the load-balance DPO
 * it contributes, and that DPO stacked from the
 * reflexion-fwabf node (which is what fills dpoi_next_node
 * with a slot in the node's next-node table).
 */
typedef struct
{
  fib_node_index_t path_list;
  dpo_id_t fwd;
  int in_use;
} fwabf_link_dpo_t;

static fwabf_link_dpo_t *link_dpos;	/* vec */

/*
 * Build the forwarding DPO for one link. The next hop is
 * 4 bytes (IPv4) or 16 bytes (IPv6, is_ip6 set) in network
 * order; the path's protocol and the forwarding chain type
 * follow the family, so an IPv6 link's DPO is an ip6
 * load-balance over the ip6 adjacency. On success returns
 * 0, a handle for fwabf_link_dpo_del, and the DPO index /
 * next-node slot (relative to the reflexion-fwabf node) the
 * data path imposes. -1 on failure.
 */
int
fwabf_link_dpo_add (const u8 *nh, int is_ip6, u32 sw_if_index, u32 *handle,
		    u32 *dpo_index, u16 *next_node)
{
  vlib_main_t *vm = vlib_get_main ();
  vlib_node_t *node;
  fib_route_path_t *paths = 0;
  fib_route_path_t path;
  fib_node_index_t pl;
  dpo_id_t fwd = DPO_INVALID;
  dpo_id_t imposed = DPO_INVALID;
  fwabf_link_dpo_t *e;
  u32 i;

  node = vlib_get_node_by_name (vm, (u8 *) "reflexion-fwabf");
  if (node == NULL)
    return -1;

  memset (&path, 0, sizeof (path));
  if (is_ip6)
    {
      path.frp_proto = DPO_PROTO_IP6;
      clib_memcpy (&path.frp_addr.ip6, nh, sizeof (path.frp_addr.ip6));
    }
  else
    {
      path.frp_proto = DPO_PROTO_IP4;
      clib_memcpy (&path.frp_addr.ip4, nh, sizeof (path.frp_addr.ip4));
    }
  path.frp_sw_if_index = sw_if_index;
  path.frp_weight = 1;
  vec_add1 (paths, path);
  pl = fib_path_list_create (FIB_PATH_LIST_FLAG_SHARED, paths);
  vec_free (paths);
  if (pl == FIB_NODE_INDEX_INVALID)
    return -1;
  fib_path_list_lock (pl);

  {
    dpo_id_t contributed = DPO_INVALID;
    fib_path_list_contribute_forwarding (pl,
					 is_ip6 ? FIB_FORW_CHAIN_TYPE_UNICAST_IP6
						: FIB_FORW_CHAIN_TYPE_UNICAST_IP4,
					 FIB_PATH_LIST_FWD_FLAG_NONE,
					 &contributed);
    /* D4-prep (VPP 27.02): dpo_lock() is no longer exported by
     * libvnet (it lost its __clib_export annotation upstream);
     * dpo_copy() is exported in both 26.06 and 27.02 and takes
     * the same lock on the copied DPO, so copy instead of
     * lock-ing the contributed DPO in place. The matching
     * release stays dpo_unlock() in fwabf_link_dpo_del. */
    dpo_copy (&fwd, &contributed);
  }
  dpo_stack_from_node (node->index, &imposed, &fwd);

  /* Reuse a vacant slot if there is one. */
  for (i = 0; i < vec_len (link_dpos); i++)
    if (!link_dpos[i].in_use)
      break;
  if (i == vec_len (link_dpos))
    vec_add2 (link_dpos, e, 1);
  else
    e = &link_dpos[i];
  e->path_list = pl;
  e->fwd = fwd;
  e->in_use = 1;

  *handle = i;
  *dpo_index = imposed.dpoi_index;
  *next_node = imposed.dpoi_next_node;
  return 0;
}

void
fwabf_link_dpo_del (u32 handle)
{
  fwabf_link_dpo_t *e;

  if (handle >= vec_len (link_dpos))
    return;
  e = &link_dpos[handle];
  if (!e->in_use)
    return;
  dpo_unlock (&e->fwd);
  fib_path_list_unlock (e->path_list);
  e->in_use = 0;
}

/* ------------------------------------------------------------------ */
/* Buffer imposition                                                   */
/* ------------------------------------------------------------------ */

/*
 * Impose a DPO on a packet: ip4-load-balance (and the
 * adjacency nodes behind it) read the DPO index from
 * vnet_buffer(b)->ip.adj_index[VLIB_TX], the ABF hand-off.
 */
void
fwabf_buffer_set_adj (vlib_buffer_t *b, u32 dpo_index)
{
  vnet_buffer (b)->ip.adj_index[VLIB_TX] = dpo_index;
}
