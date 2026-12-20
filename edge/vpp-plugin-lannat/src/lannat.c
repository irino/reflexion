/* SPDX-License-Identifier: AGPL-3.0-or-later */
/*
 * lannat.c - the reflexion-lannat plugin: node, feature
 * registration, show CLI.
 *
 * Data path: one node on the ip4-unicast feature arc,
 * ordered after the firewall (the ACL plugin's input
 * feature, acl-plugin-in-ip4-fa) and before ip4-lookup -
 * the position the original's design specifies ("applied
 * before route-lookup and after firewall"). Per packet,
 * the interface's input matches are tried in order, then
 * its output matches; the first entry whose src AND dst
 * prefixes both cover the packet selects the action,
 * whose prefix substitutions are applied (host bits
 * preserved), with the IPv4 header checksum recomputed
 * and the TCP/UDP checksum updated incrementally
 * (RFC 1624). In the deployed policy each interface
 * carries only one kind of match: the LAN interfaces
 * carry the input (forward) matches and the shared LAN
 * NAT loopback carries the output (return) matches, so
 * the input-then-output order never mixes directions on
 * one interface.
 */

#include "lannat.h"

#include <vlib/unix/plugin.h>
#include <vnet/feature/feature.h>
#include <vnet/interface_funcs.h>
#include <vnet/fib/fib_entry.h>
#include <vnet/fib/ip4_fib.h>
#include <vpp/app/version.h>

lannat_main_t lannat_main;

typedef struct
{
  u32 sw_if_index;
  u32 action_index;
  u8 matched;
} reflexion_lannat_trace_t;

static u8 *
format_reflexion_lannat_trace (u8 *s, va_list *args)
{
  CLIB_UNUSED (vlib_main_t * vm) = va_arg (*args, vlib_main_t *);
  CLIB_UNUSED (vlib_node_t * node) = va_arg (*args, vlib_node_t *);
  reflexion_lannat_trace_t *t = va_arg (*args, reflexion_lannat_trace_t *);

  if (t->matched)
    s = format (s, "reflexion-lannat: sw_if_index %d action %d",
		t->sw_if_index, t->action_index);
  else
    s = format (s, "reflexion-lannat: sw_if_index %d no match",
		t->sw_if_index);
  return s;
}

static u8 *
format_lannat_prefix (u8 *s, va_list *args)
{
  lannat_prefix_t *p = va_arg (*args, lannat_prefix_t *);
  s = format (s, "%U/%d", format_ip4_address, &p->address, p->len);
  return s;
}

/* An optional action prefix: "-" when the rewrite is absent. */
static u8 *
format_lannat_action_prefix (u8 *s, va_list *args)
{
  int has = va_arg (*args, int);
  lannat_prefix_t *p = va_arg (*args, lannat_prefix_t *);
  if (!has)
    return format (s, "-");
  return format (s, "%U", format_lannat_prefix, p);
}

/* The host-order bitmask for a prefix length. */
static_always_inline u32
lannat_mask (u8 len)
{
  if (len == 0)
    return 0;
  if (len >= 32)
    return 0xffffffff;
  return 0xffffffffu << (32 - len);
}

static_always_inline int
lannat_prefix_covers (const lannat_prefix_t *pfx, const ip4_address_t *addr)
{
  u32 mask = lannat_mask (pfx->len);
  u32 want = clib_net_to_host_u32 (pfx->address.as_u32) & mask;
  u32 have = clib_net_to_host_u32 (addr->as_u32) & mask;
  return want == have;
}

/* One 1:1 prefix substitution, host bits preserved. */
static_always_inline void
lannat_substitute (ip4_address_t *addr, const lannat_prefix_t *action)
{
  u32 mask = lannat_mask (action->len);
  u32 cur = clib_net_to_host_u32 (addr->as_u32);
  u32 base = clib_net_to_host_u32 (action->address.as_u32);
  addr->as_u32 = clib_host_to_net_u32 ((cur & ~mask) | (base & mask));
}

/*
 * RFC 1624 incremental update of a TCP/UDP checksum for
 * one address change. All values are the 16-bit words as
 * they appear on the wire. A UDP checksum of 0 means "no
 * checksum" and is left alone; a computed UDP checksum of
 * 0 is stored as 0xffff (RFC 768).
 */
static_always_inline void
lannat_l4_checksum_update (u16 *checksum_field, int is_udp,
			   const u8 old_addr[4], const u8 new_addr[4])
{
  u32 sum, hc;
  u16 old0, old1, new0, new1;

  hc = clib_net_to_host_u16 (*checksum_field);
  if (is_udp && hc == 0)
    return;
  old0 = (u16) (old_addr[0] << 8) | old_addr[1];
  old1 = (u16) (old_addr[2] << 8) | old_addr[3];
  new0 = (u16) (new_addr[0] << 8) | new_addr[1];
  new1 = (u16) (new_addr[2] << 8) | new_addr[3];
  sum = (u16) ~hc;
  sum += (u16) ~old0;
  sum += (u16) ~old1;
  sum += new0;
  sum += new1;
  sum = (sum & 0xffff) + (sum >> 16);
  sum = (sum & 0xffff) + (sum >> 16);
  hc = (u16) ~sum;
  if (is_udp && hc == 0)
    hc = 0xffff;
  *checksum_field = clib_host_to_net_u16 ((u16) hc);
}

/*
 * Apply one action to the packet whose IPv4 header is at
 * b's current data. L4 checksums are fixed only when the
 * L4 header is present in the first segment: non-first
 * fragments carry none and are left alone (the first
 * fragment carries the header and is fixed).
 */
static_always_inline void
lannat_apply_action (vlib_buffer_t *b, ip4_header_t *ip,
		     const lannat_action_t *action)
{
  u8 old_src[4], old_dst[4];
  int rewrite_src = action->has_src;
  int rewrite_dst = action->has_dst;

  clib_memcpy (old_src, ip->src_address.data, 4);
  clib_memcpy (old_dst, ip->dst_address.data, 4);

  if (rewrite_src)
    lannat_substitute (&ip->src_address, &action->nat_src);
  if (rewrite_dst)
    lannat_substitute (&ip->dst_address, &action->nat_dst);

  ip->checksum = 0;
  ip->checksum = ip4_header_checksum (ip);

  if (ip->protocol != IP_PROTOCOL_TCP && ip->protocol != IP_PROTOCOL_UDP)
    return;
  if (ip4_get_fragment_offset (ip) != 0)
    return;
  {
    u8 *l4 = (u8 *) ip + ip4_header_bytes (ip);
    u16 *field;
    u32 l4_offset = ip4_header_bytes (ip);
    if (ip->protocol == IP_PROTOCOL_TCP)
      {
	if (l4_offset + 18 > b->current_length)
	  return;
	field = (u16 *) (l4 + 16);
      }
    else
      {
	if (l4_offset + 8 > b->current_length)
	  return;
	field = (u16 *) (l4 + 6);
      }
    if (rewrite_src)
      lannat_l4_checksum_update (field, ip->protocol == IP_PROTOCOL_UDP,
				 old_src, ip->src_address.data);
    if (rewrite_dst)
      lannat_l4_checksum_update (field, ip->protocol == IP_PROTOCOL_UDP,
				 old_dst, ip->dst_address.data);
  }
}

/* First match wins, over one match list. */
static_always_inline const lannat_action_t *
lannat_lookup (lannat_main_t *lm, const lannat_match_t *matches,
	       const ip4_header_t *ip)
{
  uword i;
  vec_foreach_index (i, matches)
    {
      const lannat_match_t *m = &matches[i];
      if (m->action_index >= vec_len (lm->actions))
	continue;
      if (lannat_prefix_covers (&m->src, &ip->src_address)
	  && lannat_prefix_covers (&m->dst, &ip->dst_address))
	return &lm->actions[m->action_index];
    }
  return 0;
}

#define foreach_reflexion_lannat_error \
  _ (TRANSLATED, "packets translated") \
  _ (NO_MATCH, "packets not matched (passed)")

typedef enum
{
#define _(sym, str) REFLEXION_LANNAT_ERROR_##sym,
  foreach_reflexion_lannat_error
#undef _
    REFLEXION_LANNAT_N_ERROR,
} reflexion_lannat_error_t;

static char *reflexion_lannat_error_strings[] = {
#define _(sym, string) string,
  foreach_reflexion_lannat_error
#undef _
};

typedef enum
{
  REFLEXION_LANNAT_NEXT_LOOKUP,
  REFLEXION_LANNAT_N_NEXT,
} reflexion_lannat_next_t;

VLIB_NODE_FN (reflexion_lannat_node)
(vlib_main_t *vm, vlib_node_runtime_t *node, vlib_frame_t *frame)
{
  lannat_main_t *lm = &lannat_main;
  u32 n_left_from, *from, *to_next;
  reflexion_lannat_next_t next_index;

  from = vlib_frame_vector_args (frame);
  n_left_from = frame->n_vectors;
  next_index = node->cached_next_index;

  while (n_left_from > 0)
    {
      u32 n_left_to_next;

      vlib_get_next_frame (vm, node, next_index, to_next, n_left_to_next);

      while (n_left_from > 0 && n_left_to_next > 0)
	{
	  u32 bi0;
	  vlib_buffer_t *b0;
	  u32 next0 = REFLEXION_LANNAT_NEXT_LOOKUP;
	  u32 sw_if_index0;
	  ip4_header_t *ip0;
	  const lannat_action_t *action0 = 0;
	  u32 action_index0 = ~0;

	  bi0 = from[0];
	  from += 1;
	  n_left_from -= 1;
	  to_next[0] = bi0;
	  to_next += 1;
	  n_left_to_next -= 1;

	  b0 = vlib_get_buffer (vm, bi0);
	  sw_if_index0 = vnet_buffer (b0)->sw_if_index[VLIB_RX];
	  ip0 = vlib_buffer_get_current (b0);

	  if (sw_if_index0 < vec_len (lm->ifaces))
	    {
	      lannat_iface_t *iface = &lm->ifaces[sw_if_index0];
	      action0 = lannat_lookup (lm, iface->input_matches, ip0);
	      if (action0 == 0)
		action0 = lannat_lookup (lm, iface->output_matches, ip0);
	      if (action0 != 0)
		action_index0 =
		  (u32) (action0 - lm->actions);
	    }

	  if (action0 != 0)
	    {
	      lannat_apply_action (b0, ip0, action0);
	      vlib_node_increment_counter (vm, reflexion_lannat_node.index,
					   REFLEXION_LANNAT_ERROR_TRANSLATED,
					   1);
	    }
	  else
	    {
	      vlib_node_increment_counter (vm, reflexion_lannat_node.index,
					   REFLEXION_LANNAT_ERROR_NO_MATCH, 1);
	    }

	  if (PREDICT_FALSE ((node->flags & VLIB_NODE_FLAG_TRACE)
			     && (b0->flags & VLIB_BUFFER_IS_TRACED)))
	    {
	      reflexion_lannat_trace_t *t =
		vlib_add_trace (vm, node, b0, sizeof (*t));
	      t->sw_if_index = sw_if_index0;
	      t->action_index = action_index0;
	      t->matched = action0 != 0;
	    }

	  vnet_feature_next (&next0, b0);
	  vlib_validate_buffer_enqueue_x1 (vm, node, next_index, to_next,
					   n_left_to_next, bi0, next0);
	}

      vlib_put_next_frame (vm, node, next_index, n_left_to_next);
    }

  return frame->n_vectors;
}

VLIB_REGISTER_NODE (reflexion_lannat_node) = {
  .name = "reflexion-lannat",
  .vector_size = sizeof (u32),
  .format_trace = format_reflexion_lannat_trace,
  .type = VLIB_NODE_TYPE_INTERNAL,
  .n_errors = ARRAY_LEN (reflexion_lannat_error_strings),
  .error_strings = reflexion_lannat_error_strings,
  .n_next_nodes = REFLEXION_LANNAT_N_NEXT,
  .next_nodes = {
    [REFLEXION_LANNAT_NEXT_LOOKUP] = "ip4-lookup",
  },
};

VNET_FEATURE_INIT (reflexion_lannat, static) = {
  .arc_name = "ip4-unicast",
  .node_name = "reflexion-lannat",
  .runs_before = VNET_FEATURES ("ip4-lookup"),
  .runs_after = VNET_FEATURES ("acl-plugin-in-ip4-fa"),
};


/*
 * reflexion-dscp-mark (F41): DSCP marking for
 * application identification. The upstream
 * policer-classify mark-and-transmit action writes
 * the DSCP at b->data + 15, ignoring current_data,
 * so on AF-XDP -- where the packet sits 256 bytes
 * past b->data -- the mark lands in the UMEM
 * headroom and never reaches the wire (tranche 12:
 * skip-17 classify hits and policing correct, tos
 * 0x0 on the wire; probe and disassembly in the
 * .api file's comment). Classification and policing
 * therefore stay with policer-classify, its actions
 * reduced to transmit/drop, and this node --
 * ordered after ip4-policer-classify, so a packet
 * the threshold policer dropped never reaches it,
 * and before reflexion-lannat, so it matches the
 * same pre-translation addresses the classifier
 * saw -- re-matches the application rules against
 * the packet at its current data and writes the
 * DSCP there, ECN bits preserved, header checksum
 * recomputed. The write is placement-independent:
 * normal (b->data) and AF-XDP (+256) packets mark
 * identically, and no second classify window is
 * needed for the marking half.
 *
 * The node also repairs the shallow virtual
 * reassembly cache (F43, tranche 13).
 * ip4-sv-reassembly-feature caches the L4 ports,
 * protocol, TCP flags / ICMP type and sequence
 * number in the buffer opaque (ip.reass) for
 * NAT44, and it is constrained to run before
 * ip4-policer-classify. The policer-classify node
 * then writes the classify entry's opaque_index
 * and hash over the tail of that cache
 * (l2_classify.opaque_index / hash overlap
 * save_rewrite_length / ip_proto /
 * icmp_type_or_tcp_flags / the fragment bits /
 * tcp_seq_number). With the opaque_index this
 * product programs (~0) the cached protocol and
 * flags/type become 0xff, so a NAT44 slowpath
 * running after policer-classify rejects every new
 * session ("non-SYN packet try to create session",
 * "unsupported ICMP type") while the marking
 * counters still increase -- tranche 13 exactly.
 * Before this node existed the arc happened to
 * order policer-classify after nat-pre-in2out, so
 * NAT44 read the cache first and tranche 12
 * passed; registering this node flipped the
 * unconstrained policer-vs-NAT order. Running this
 * node before the reassembly feature instead is
 * not available: that ordering is cyclic against
 * the upstream reassembly-before-policer
 * constraint and VPP refuses the arc at startup
 * (probe-verified). So this node, pinned after
 * policer-classify and before nat-pre-in2out /
 * nat-pre-out2in, recomputes the clobbered cache
 * fields from the packet at its current data --
 * the same values the reassembly feature wrote
 * (probe-verified byte-for-byte on the pinned
 * 27.02, including first-fragment form) -- before
 * NAT44 reads them. The cached ports and TCP ack
 * number are not overlapped and are left alone.
 * Live re-validation is tranche 14.
 */

typedef struct
{
  u32 sw_if_index;
  u8 dscp;
  u8 matched;
} reflexion_dscp_mark_trace_t;

static u8 *
format_reflexion_dscp_mark_trace (u8 *s, va_list *args)
{
  CLIB_UNUSED (vlib_main_t * vm) = va_arg (*args, vlib_main_t *);
  CLIB_UNUSED (vlib_node_t * node) = va_arg (*args, vlib_node_t *);
  reflexion_dscp_mark_trace_t *t =
    va_arg (*args, reflexion_dscp_mark_trace_t *);

  if (t->matched)
    s = format (s, "reflexion-dscp-mark: sw_if_index %d dscp %d",
		t->sw_if_index, t->dscp);
  else
    s = format (s, "reflexion-dscp-mark: sw_if_index %d no match",
		t->sw_if_index);
  return s;
}

/* First match wins, over one interface's rule list.
   A port rule needs the L4 header in the first
   segment: non-first fragments carry none and do
   not match (the classify sessions they mirror
   hash the fragment payload as if it were ports;
   not marking a non-first fragment is the safer
   divergence, and the first fragment marks). */
static_always_inline const dscp_mark_rule_t *
dscp_mark_lookup (const dscp_mark_rule_t *rules, vlib_buffer_t *b,
		  const ip4_header_t *ip)
{
  uword i;
  vec_foreach_index (i, rules)
    {
      const dscp_mark_rule_t *r = &rules[i];
      const ip4_address_t *addr =
	r->dst_form ? &ip->dst_address : &ip->src_address;
      if (!lannat_prefix_covers (&r->prefix, addr))
	continue;
      if (r->proto != 0 && r->proto != ip->protocol)
	continue;
      if (r->has_ports)
	{
	  u32 l4_offset;
	  u16 port;
	  if (ip->protocol != IP_PROTOCOL_TCP
	      && ip->protocol != IP_PROTOCOL_UDP)
	    continue;
	  if (ip4_get_fragment_offset (ip) != 0)
	    continue;
	  l4_offset = ip4_header_bytes (ip);
	  if (l4_offset + 4 > b->current_length)
	    continue;
	  port = clib_net_to_host_u16 (
	    *(u16 *) ((u8 *) ip + l4_offset + (r->dst_form ? 2 : 0)));
	  if (port < r->port_first || port > r->port_last)
	    continue;
	}
      return r;
    }
  return 0;
}

/*
 * Recompute the ip.reass cache fields the
 * policer-classify node clobbered with the classify
 * entry's opaque_index and hash (see the node
 * comment above, F43): save_rewrite_length,
 * ip_proto, icmp_type_or_tcp_flags, the fragment
 * bits and tcp_seq_number, in the form
 * ip4-sv-reassembly-feature wrote them. A non-first
 * fragment carries no L4 header in this segment, so
 * its flags/type and sequence are zeroed; the
 * reassembly feature normally holds such fragments
 * before this node in any case. When the
 * reassembly feature did not run (no NAT44 on the
 * interface) the same values are what it would
 * have written, and the fields it overlays are not
 * read again on the lookup path.
 */
static_always_inline void
dscp_mark_repair_reass_cache (vlib_buffer_t *b, const ip4_header_t *ip)
{
  vnet_buffer_opaque_t *o = vnet_buffer (b);
  u32 l4_offset = ip4_header_bytes (ip);
  u8 flags_type = 0;
  u32 seq_number = 0;
  int l4_truncated = 0;

  if (ip4_get_fragment_offset (ip) == 0)
    {
      const u8 *l4 = (const u8 *) ip + l4_offset;
      if (ip->protocol == IP_PROTOCOL_TCP)
	{
	  if (l4_offset + 14 <= b->current_length)
	    {
	      flags_type = l4[13];
	      clib_memcpy (&seq_number, l4 + 4, 4);
	    }
	  else
	    l4_truncated = 1;
	}
      else if (ip->protocol == IP_PROTOCOL_ICMP)
	{
	  if (l4_offset + 1 <= b->current_length)
	    flags_type = l4[0];
	  else
	    l4_truncated = 1;
	}
    }

  o->ip.save_rewrite_length = 0;
  o->ip.reass.ip_proto = ip->protocol;
  o->ip.reass.icmp_type_or_tcp_flags = flags_type;
  /* The fragment-bits byte as a whole: the classify
     opaque write set every bit, and the bit layout
     differs between the pinned trees (the Makefile
     probes the tree's buffer.h, F43). */
  {
    u8 *frag_bits = (u8 *) &o->ip.reass.icmp_type_or_tcp_flags + 1;
    int is_non_first = ip4_get_fragment_offset (ip) != 0;
#ifdef REFLEXION_REASS_NO_IS_FRAGMENT
    *frag_bits = (u8) (is_non_first | (l4_truncated << 1));
#else
    *frag_bits = (u8) ((ip4_is_fragment (ip) != 0) |
		       (is_non_first << 1) | (l4_truncated << 2));
#endif
  }
  o->ip.reass.tcp_seq_number = seq_number;
}

#define foreach_reflexion_dscp_mark_error \
  _ (MARKED, "packets marked")            \
  _ (NO_MATCH, "packets not matched (passed)")

typedef enum
{
#define _(sym, str) REFLEXION_DSCP_MARK_ERROR_##sym,
  foreach_reflexion_dscp_mark_error
#undef _
    REFLEXION_DSCP_MARK_N_ERROR,
} reflexion_dscp_mark_error_t;

static char *reflexion_dscp_mark_error_strings[] = {
#define _(sym, string) string,
  foreach_reflexion_dscp_mark_error
#undef _
};

typedef enum
{
  REFLEXION_DSCP_MARK_NEXT_LOOKUP,
  REFLEXION_DSCP_MARK_N_NEXT,
} reflexion_dscp_mark_next_t;

VLIB_NODE_FN (reflexion_dscp_mark_node)
(vlib_main_t *vm, vlib_node_runtime_t *node, vlib_frame_t *frame)
{
  lannat_main_t *lm = &lannat_main;
  u32 n_left_from, *from, *to_next;
  reflexion_dscp_mark_next_t next_index;

  from = vlib_frame_vector_args (frame);
  n_left_from = frame->n_vectors;
  next_index = node->cached_next_index;

  while (n_left_from > 0)
    {
      u32 n_left_to_next;

      vlib_get_next_frame (vm, node, next_index, to_next, n_left_to_next);

      while (n_left_from > 0 && n_left_to_next > 0)
	{
	  u32 bi0;
	  vlib_buffer_t *b0;
	  u32 next0 = REFLEXION_DSCP_MARK_NEXT_LOOKUP;
	  u32 sw_if_index0;
	  ip4_header_t *ip0;
	  const dscp_mark_rule_t *rule0 = 0;

	  bi0 = from[0];
	  from += 1;
	  n_left_from -= 1;
	  to_next[0] = bi0;
	  to_next += 1;
	  n_left_to_next -= 1;

	  b0 = vlib_get_buffer (vm, bi0);
	  sw_if_index0 = vnet_buffer (b0)->sw_if_index[VLIB_RX];
	  ip0 = vlib_buffer_get_current (b0);

	  dscp_mark_repair_reass_cache (b0, ip0);

	  if (sw_if_index0 < vec_len (lm->ifaces))
	    rule0 = dscp_mark_lookup (lm->ifaces[sw_if_index0].mark_rules,
				      b0, ip0);

	  if (rule0 != 0)
	    {
	      ip0->tos = (u8) ((rule0->dscp << 2) | (ip0->tos & 0x3));
	      ip0->checksum = 0;
	      ip0->checksum = ip4_header_checksum (ip0);
	      vlib_node_increment_counter (
		vm, reflexion_dscp_mark_node.index,
		REFLEXION_DSCP_MARK_ERROR_MARKED, 1);
	    }
	  else
	    {
	      vlib_node_increment_counter (
		vm, reflexion_dscp_mark_node.index,
		REFLEXION_DSCP_MARK_ERROR_NO_MATCH, 1);
	    }

	  if (PREDICT_FALSE ((node->flags & VLIB_NODE_FLAG_TRACE)
			     && (b0->flags & VLIB_BUFFER_IS_TRACED)))
	    {
	      reflexion_dscp_mark_trace_t *t =
		vlib_add_trace (vm, node, b0, sizeof (*t));
	      t->sw_if_index = sw_if_index0;
	      t->dscp = rule0 != 0 ? rule0->dscp : 0;
	      t->matched = rule0 != 0;
	    }

	  vnet_feature_next (&next0, b0);
	  vlib_validate_buffer_enqueue_x1 (vm, node, next_index, to_next,
					   n_left_to_next, bi0, next0);
	}

      vlib_put_next_frame (vm, node, next_index, n_left_to_next);
    }

  return frame->n_vectors;
}

VLIB_REGISTER_NODE (reflexion_dscp_mark_node) = {
  .name = "reflexion-dscp-mark",
  .vector_size = sizeof (u32),
  .format_trace = format_reflexion_dscp_mark_trace,
  .type = VLIB_NODE_TYPE_INTERNAL,
  .n_errors = ARRAY_LEN (reflexion_dscp_mark_error_strings),
  .error_strings = reflexion_dscp_mark_error_strings,
  .n_next_nodes = REFLEXION_DSCP_MARK_N_NEXT,
  .next_nodes = {
    [REFLEXION_DSCP_MARK_NEXT_LOOKUP] = "ip4-lookup",
  },
};

VNET_FEATURE_INIT (reflexion_dscp_mark, static) = {
  .arc_name = "ip4-unicast",
  .node_name = "reflexion-dscp-mark",
  .runs_before = VNET_FEATURES ("ip4-lookup", "reflexion-lannat",
				"nat-pre-in2out", "nat-pre-out2in"),
  .runs_after = VNET_FEATURES ("ip4-policer-classify"),
};


/*
 * Local-control delivery past NAT44 (F46/F48): see
 * the reflexion_local_control_set comment in
 * reflexion_lannat.api. A packet addressed to a local
 * /32 in the packet's FIB skips the rest of the
 * ip4-unicast arc, nat-pre-out2in included, and goes
 * straight to ip4-lookup, where the receive entry
 * delivers it to ip4-local / the linux-cp punt, when
 * either its protocol is one NAT44 cannot translate
 * (not TCP/UDP/ICMP -- OSPF proto 89 is the live
 * case, F46) or its TTL is 1 (F48: NAT44 out2in
 * applies its transit TTL check before any session,
 * static-mapping or identity-mapping arbitration, so
 * a TTL-1 packet addressed to this box -- a BGP OPEN,
 * whose sender sets IP_TTL 1 on the connected socket
 * while the handshake rode the default TTL -- dies
 * with ICMP time-exceeded and never reaches the
 * identity mapping; probe-verified on the pinned
 * VPP for TCP/UDP/ICMP, SYN included, and for
 * session replies and static forwards alike, so
 * diverting the TTL-1 form cannot take delivery away
 * from any NAT44 arbitration that would have
 * succeeded). TTL above 1 TCP/UDP/ICMP stays on the
 * arc: NAT44 owns its arbitration (session, static
 * mapping, then the agent's WAN-address identity
 * mapping). The packet is read at its current data
 * (the AF-XDP placement is b->data + 256, F36/F41)
 * and no buffer opaque field is touched, so a packet
 * that is not diverted reaches NAT44 with the
 * sv-reassembly cache exactly as the dscp-mark repair
 * left it (F43).
 */
#define foreach_reflexion_local_control_error         \
  _ (DIVERTED, "local-destined packets diverted to lookup") \
  _ (DIVERTED_TTL, "ttl-1 local-destined packets diverted to lookup") \
  _ (PASSED, "packets passed down the arc")

typedef enum
{
#define _(sym, str) REFLEXION_LOCAL_CONTROL_ERROR_##sym,
  foreach_reflexion_local_control_error
#undef _
    REFLEXION_LOCAL_CONTROL_N_ERROR,
} reflexion_local_control_error_t;

static char *reflexion_local_control_error_strings[] = {
#define _(sym, string) string,
  foreach_reflexion_local_control_error
#undef _
};

typedef enum
{
  REFLEXION_LOCAL_CONTROL_NEXT_LOOKUP,
  REFLEXION_LOCAL_CONTROL_N_NEXT,
} reflexion_local_control_next_t;

typedef struct
{
  u32 sw_if_index;
  u8 protocol;
  u8 ttl;
  u8 diverted;
} reflexion_local_control_trace_t;

static u8 *
format_reflexion_local_control_trace (u8 *s, va_list *args)
{
  CLIB_UNUSED (vlib_main_t * vm) = va_arg (*args, vlib_main_t *);
  CLIB_UNUSED (vlib_node_t * node) = va_arg (*args, vlib_node_t *);
  reflexion_local_control_trace_t *t =
    va_arg (*args, reflexion_local_control_trace_t *);

  s = format (s, "reflexion-local-control: sw_if_index %d proto %u ttl %u %s",
	      t->sw_if_index, t->protocol, t->ttl,
	      t->diverted ? "diverted to ip4-lookup" : "passed");
  return s;
}

/* Whether dst is a local /32 (a receive entry) in the
   given FIB: the WAN interface address, a loopback or
   a DHCP-learned address alike. A connected prefix, an
   adjacency or a drop entry is not local delivery.
   The FIB index must come from
   vlib_buffer_get_ip4_fib_index: the buffer field
   named ip.fib_index is a save_protocol union the
   sv-reassembly cache writes for TCP/UDP, and reading
   it as a FIB index (the F46 form, harmless only
   while the value happened to be the default FIB)
   crashes the lookup once TTL-1 TCP reaches this
   node (F48 probe). */
static_always_inline int
local_control_dst_is_local (u32 fib_index, const ip4_address_t *dst)
{
  fib_node_index_t entry = ip4_fib_table_lookup (ip4_fib_get (fib_index), dst, 32);
  const fib_prefix_t *prefix;

  if (entry == FIB_NODE_INDEX_INVALID)
    return 0;
  prefix = fib_entry_get_prefix (entry);
  if (prefix->fp_len != 32)
    return 0;
  return (fib_entry_get_flags (entry) & FIB_ENTRY_FLAG_LOCAL) != 0;
}

VLIB_NODE_FN (reflexion_local_control_node)
(vlib_main_t *vm, vlib_node_runtime_t *node, vlib_frame_t *frame)
{
  u32 n_left_from, *from, *to_next;
  reflexion_local_control_next_t next_index;

  from = vlib_frame_vector_args (frame);
  n_left_from = frame->n_vectors;
  next_index = node->cached_next_index;

  while (n_left_from > 0)
    {
      u32 n_left_to_next;

      vlib_get_next_frame (vm, node, next_index, to_next, n_left_to_next);

      while (n_left_from > 0 && n_left_to_next > 0)
	{
	  u32 bi0;
	  vlib_buffer_t *b0;
	  u32 next0 = REFLEXION_LOCAL_CONTROL_NEXT_LOOKUP;
	  u32 sw_if_index0;
	  ip4_header_t *ip0;
	  int diverted = 0;

	  bi0 = from[0];
	  from += 1;
	  n_left_from -= 1;
	  to_next[0] = bi0;
	  to_next += 1;
	  n_left_to_next -= 1;

	  b0 = vlib_get_buffer (vm, bi0);
	  sw_if_index0 = vnet_buffer (b0)->sw_if_index[VLIB_RX];
	  ip0 = vlib_buffer_get_current (b0);

	  /* TCP/UDP/ICMP above TTL 1 stay on the arc:
	     NAT44 owns their arbitration (session, static
	     mapping, then the agent's WAN-address identity
	     mapping, F46). A protocol NAT44 cannot
	     translate -- so no session or mapping can
	     exist for it -- may bypass out2in when it is
	     addressed to this box, and so may any
	     local-destined packet at TTL 1, which NAT44
	     would kill with ICMP time-exceeded before
	     arbitrating at all (F48, the BGP OPEN case). */
	  if ((ip0->ttl <= 1
	       || (ip0->protocol != IP_PROTOCOL_TCP
		   && ip0->protocol != IP_PROTOCOL_UDP
		   && ip0->protocol != IP_PROTOCOL_ICMP))
	      && local_control_dst_is_local (
		   vlib_buffer_get_ip4_fib_index (b0),
		   &ip0->dst_address))
	    diverted = 1;

	  if (diverted)
	    vlib_node_increment_counter (
	      vm, reflexion_local_control_node.index,
	      ip0->ttl <= 1
		? REFLEXION_LOCAL_CONTROL_ERROR_DIVERTED_TTL
		: REFLEXION_LOCAL_CONTROL_ERROR_DIVERTED,
	      1);
	  else
	    {
	      vlib_node_increment_counter (
		vm, reflexion_local_control_node.index,
		REFLEXION_LOCAL_CONTROL_ERROR_PASSED, 1);
	      vnet_feature_next (&next0, b0);
	    }

	  if (PREDICT_FALSE ((node->flags & VLIB_NODE_FLAG_TRACE)
			     && (b0->flags & VLIB_BUFFER_IS_TRACED)))
	    {
	      reflexion_local_control_trace_t *t =
		vlib_add_trace (vm, node, b0, sizeof (*t));
	      t->sw_if_index = sw_if_index0;
	      t->protocol = ip0->protocol;
	      t->ttl = ip0->ttl;
	      t->diverted = diverted;
	    }

	  vlib_validate_buffer_enqueue_x1 (vm, node, next_index, to_next,
					   n_left_to_next, bi0, next0);
	}

      vlib_put_next_frame (vm, node, next_index, n_left_to_next);
    }

  return frame->n_vectors;
}

VLIB_REGISTER_NODE (reflexion_local_control_node) = {
  .name = "reflexion-local-control",
  .vector_size = sizeof (u32),
  .format_trace = format_reflexion_local_control_trace,
  .type = VLIB_NODE_TYPE_INTERNAL,
  .n_errors = ARRAY_LEN (reflexion_local_control_error_strings),
  .error_strings = reflexion_local_control_error_strings,
  .n_next_nodes = REFLEXION_LOCAL_CONTROL_N_NEXT,
  .next_nodes = {
    [REFLEXION_LOCAL_CONTROL_NEXT_LOOKUP] = "ip4-lookup",
  },
};

VNET_FEATURE_INIT (reflexion_local_control, static) = {
  .arc_name = "ip4-unicast",
  .node_name = "reflexion-local-control",
  .runs_before = VNET_FEATURES ("ip4-lookup", "nat-pre-out2in"),
  .runs_after = VNET_FEATURES ("reflexion-dscp-mark"),
};

static clib_error_t *
show_reflexion_lannat_fn (vlib_main_t *vm, unformat_input_t *input,
			  vlib_cli_command_t *cmd)
{
  lannat_main_t *lm = &lannat_main;
  uword i, j;

  vlib_cli_output (vm, "actions (%u):", (u32) vec_len (lm->actions));
  vec_foreach_index (i, lm->actions)
    {
      lannat_action_t *a = &lm->actions[i];
      vlib_cli_output (vm, "  [%u] src %U dst %U", (u32) i,
		       format_lannat_action_prefix, (int) a->has_src,
		       &a->nat_src, format_lannat_action_prefix,
		       (int) a->has_dst, &a->nat_dst);
    }
  vec_foreach_index (i, lm->ifaces)
    {
      lannat_iface_t *iface = &lm->ifaces[i];
      const char *kind;
      int k;
      if (vec_len (iface->input_matches) == 0
	  && vec_len (iface->output_matches) == 0
	  && vec_len (iface->mark_rules) == 0
	  && !iface->local_control_feature_enabled)
	continue;
      vlib_cli_output (vm, "interface %U:", format_vnet_sw_if_index_name,
		       lm->vnet_main, (u32) i);
      if (iface->local_control_feature_enabled)
	vlib_cli_output (vm, "  local-control enabled");
      for (k = 0; k < 2; k++)
	{
	  lannat_match_t *matches =
	    k == 0 ? iface->input_matches : iface->output_matches;
	  kind = k == 0 ? "input" : "output";
	  vec_foreach_index (j, matches)
	    {
	      lannat_match_t *m = &matches[j];
	      vlib_cli_output (vm, "  %s match src %U dst %U action %u",
			       kind, format_lannat_prefix, &m->src,
			       format_lannat_prefix, &m->dst,
			       m->action_index);
	    }
	}
      vec_foreach_index (j, iface->mark_rules)
	{
	  dscp_mark_rule_t *r = &iface->mark_rules[j];
	  vlib_cli_output (
	    vm, "  dscp-mark %s %U proto %u ports %u-%u dscp %u",
	    r->dst_form ? "dst" : "src", format_lannat_prefix, &r->prefix,
	    r->proto, r->has_ports ? r->port_first : 0,
	    r->has_ports ? r->port_last : 0, r->dscp);
	}
    }
  return 0;
}

VLIB_CLI_COMMAND (show_reflexion_lannat_command, static) = {
  .path = "show reflexion-lannat",
  .short_help = "show reflexion-lannat",
  .function = show_reflexion_lannat_fn,
};

static clib_error_t *
reflexion_lannat_init (vlib_main_t *vm)
{
  lannat_main_t *lm = &lannat_main;
  lm->vlib_main = vm;
  lm->vnet_main = vnet_get_main ();
  return 0;
}

VLIB_INIT_FUNCTION (reflexion_lannat_init);

VLIB_PLUGIN_REGISTER () = {
  .version = VPP_BUILD_VER,
  .description = "reflexion LAN NAT 1:1, DSCP marking and local-control delivery (own plugin)",
};
