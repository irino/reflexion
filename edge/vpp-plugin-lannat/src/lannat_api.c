/* SPDX-License-Identifier: AGPL-3.0-or-later */
/*
 * lannat_api.c - binary-API handlers for the
 * reflexion-lannat plugin.
 *
 * The message structs and the registration boilerplate
 * come from reflexion_lannat.api, generated at build time
 * by the pinned tree's own vppapigen (the generated
 * reflexion_lannat.api.c is included at the bottom of
 * this file; the two pinned VPP versions generate
 * different registration styles and each build uses its
 * own tree's output). Handlers work in host byte order:
 * every message is autoendian, and the *_END reply macros
 * convert on the way out, on both pinned versions.
 */

#include "lannat.h"

#include <vlibapi/api.h>
/* The server-side API declarations: <vlib/api/api.h> on
   27.02 (which also declares vl_api_send_msg_end),
   <vlibmemory/api.h> on 26.06. */
#if __has_include(<vlib/api/api.h>)
#include <vlib/api/api.h>
#elif __has_include(<vlibmemory/api.h>)
#include <vlibmemory/api.h>
#endif
#include <vnet/api_errno.h>

#define vl_typedefs
#include "reflexion_lannat.api.h"
#undef vl_typedefs
#include "reflexion_lannat.api_enum.h"

#define REPLY_MSG_ID_BASE lannat_main.msg_id_base
#include <vlibapi/api_helper_macros.h>

/* Cap on the actions array / one interface's match list,
   far above any real LAN NAT policy. */
#define LANNAT_MAX_ENTRIES 1024

static void
prefix_from_api (lannat_prefix_t *out,
		 const vl_api_reflexion_lannat_prefix_t *in)
{
  clib_memcpy (out->address.data, in->address, 4);
  out->len = in->len;
}

static void
prefix_to_api (vl_api_reflexion_lannat_prefix_t *out,
	       const lannat_prefix_t *in)
{
  clib_memcpy (out->address, in->address.data, 4);
  out->len = in->len;
}

static void
action_to_api (vl_api_reflexion_lannat_action_t *out,
	       const lannat_action_t *in)
{
  out->has_src = in->has_src;
  prefix_to_api (&out->nat_src, &in->nat_src);
  out->has_dst = in->has_dst;
  prefix_to_api (&out->nat_dst, &in->nat_dst);
}

static void
match_to_api (vl_api_reflexion_lannat_match_t *out, const lannat_match_t *in)
{
  prefix_to_api (&out->src, &in->src);
  prefix_to_api (&out->dst, &in->dst);
  out->action_index = in->action_index;
}

static int
prefix_is_valid (const vl_api_reflexion_lannat_prefix_t *p)
{
  return p->len <= 32;
}

static int
sw_if_index_is_valid (lannat_main_t *lm, u32 sw_if_index)
{
  vnet_main_t *vnm = lm->vnet_main;
  return sw_if_index < vec_len (vnm->interface_main.sw_interfaces);
}

static void
vl_api_reflexion_lannat_action_add_del_t_handler (
  vl_api_reflexion_lannat_action_add_del_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_lannat_action_add_del_reply_t *rmp;
  int rv = 0;
  u32 i;

  if (mp->is_add)
    {
      if (mp->count > LANNAT_MAX_ENTRIES)
	{
	  rv = VNET_API_ERROR_INVALID_ARGUMENT;
	  goto out;
	}
      for (i = 0; i < mp->count; i++)
	{
	  vl_api_reflexion_lannat_action_t *a = &mp->actions[i];
	  if ((a->has_src && !prefix_is_valid (&a->nat_src))
	      || (a->has_dst && !prefix_is_valid (&a->nat_dst)))
	    {
	      rv = VNET_API_ERROR_INVALID_ARGUMENT;
	      goto out;
	    }
	}
      /* The add carries the whole array and replaces it,
	 exactly as the fork's message does. */
      vec_reset_length (lm->actions);
      vec_resize (lm->actions, mp->count);
      for (i = 0; i < mp->count; i++)
	{
	  vl_api_reflexion_lannat_action_t *a = &mp->actions[i];
	  lm->actions[i].has_src = a->has_src;
	  lm->actions[i].has_dst = a->has_dst;
	  prefix_from_api (&lm->actions[i].nat_src, &a->nat_src);
	  prefix_from_api (&lm->actions[i].nat_dst, &a->nat_dst);
	}
    }
  else
    {
      /* The delete is the fork's clear-all: no array. */
      vec_reset_length (lm->actions);
    }

out:
  REPLY_MACRO_END (VL_API_REFLEXION_LANNAT_ACTION_ADD_DEL_REPLY);
}

static void
vl_api_reflexion_lannat_attach_detach_match_acls_t_handler (
  vl_api_reflexion_lannat_attach_detach_match_acls_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_lannat_attach_detach_match_acls_reply_t *rmp;
  int rv = 0;
  lannat_iface_t *iface;
  u32 i;

  if (!sw_if_index_is_valid (lm, mp->sw_if_index))
    {
      rv = VNET_API_ERROR_INVALID_ARGUMENT;
      goto out;
    }
  iface = lannat_iface_get (lm, mp->sw_if_index);

  if (mp->is_add)
    {
      if (mp->total_match_count > LANNAT_MAX_ENTRIES
	  || mp->input_match_count > mp->total_match_count)
	{
	  rv = VNET_API_ERROR_INVALID_ARGUMENT;
	  goto out;
	}
      for (i = 0; i < mp->total_match_count; i++)
	{
	  vl_api_reflexion_lannat_match_t *m = &mp->matches[i];
	  if (!prefix_is_valid (&m->src) || !prefix_is_valid (&m->dst)
	      || m->action_index >= vec_len (lm->actions))
	    {
	      rv = VNET_API_ERROR_INVALID_ARGUMENT;
	      goto out;
	    }
	}
      /* The attach carries the interface's whole list and
	 replaces it; the first input_match_count entries
	 are the input matches, the rest the output
	 matches, as in the fork's message. */
      vec_reset_length (iface->input_matches);
      vec_reset_length (iface->output_matches);
      for (i = 0; i < mp->total_match_count; i++)
	{
	  vl_api_reflexion_lannat_match_t *m = &mp->matches[i];
	  lannat_match_t *dst;
	  if (i < mp->input_match_count)
	    vec_add2 (iface->input_matches, dst, 1);
	  else
	    vec_add2 (iface->output_matches, dst, 1);
	  prefix_from_api (&dst->src, &m->src);
	  prefix_from_api (&dst->dst, &m->dst);
	  dst->action_index = m->action_index;
	}
      /* Enable only on the transition (F26/F27): VPP
	 does not dedupe, so a re-attach without detach
	 would put the node on the arc twice, and an
	 attach with an empty match list must leave the
	 feature disabled, not enabled with no matches. */
      if (mp->total_match_count > 0 && !iface->feature_enabled)
	{
	  rv = vnet_feature_enable_disable ("ip4-unicast",
					    "reflexion-lannat",
					    mp->sw_if_index, 1, 0, 0);
	  if (rv != 0)
	    rv = VNET_API_ERROR_INVALID_ARGUMENT;
	  else
	    iface->feature_enabled = 1;
	}
      else if (mp->total_match_count == 0 && iface->feature_enabled)
	{
	  rv = vnet_feature_enable_disable ("ip4-unicast",
					    "reflexion-lannat",
					    mp->sw_if_index, 0, 0, 0);
	  if (rv != 0)
	    rv = VNET_API_ERROR_INVALID_ARGUMENT;
	  else
	    iface->feature_enabled = 0;
	}
    }
  else
    {
      /* The detach carries no list: clear and disable,
	 but only on the transition — disabling an
	 already-disabled feature is a no-op success, and
	 a repeated detach must not eat an enable that a
	 later attach legitimately made. */
      vec_reset_length (iface->input_matches);
      vec_reset_length (iface->output_matches);
      if (iface->feature_enabled)
	{
	  rv = vnet_feature_enable_disable ("ip4-unicast",
					    "reflexion-lannat",
					    mp->sw_if_index, 0, 0, 0);
	  if (rv != 0)
	    rv = VNET_API_ERROR_INVALID_ARGUMENT;
	  else
	    iface->feature_enabled = 0;
	}
    }

out:
  REPLY_MACRO_END (VL_API_REFLEXION_LANNAT_ATTACH_DETACH_MATCH_ACLS_REPLY);
}

static void
vl_api_reflexion_lannat_action_dump_t_handler (
  vl_api_reflexion_lannat_action_dump_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_lannat_action_details_t *rmp;
  vl_api_registration_t *rp;
  u32 context = mp->context;
  uword i;

  rp = vl_api_client_index_to_registration (mp->client_index);
  if (rp == 0)
    return;

  vec_foreach_index (i, lm->actions)
    {
      REPLY_MACRO_DETAILS4_END (VL_API_REFLEXION_LANNAT_ACTION_DETAILS, rp,
				context, ({
				  rmp->action_index = (u32) i;
				  action_to_api (&rmp->action,
						 &lm->actions[i]);
				}));
    }
}

static void
vl_api_reflexion_lannat_attach_dump_t_handler (
  vl_api_reflexion_lannat_attach_dump_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_lannat_attach_details_t *rmp;
  vl_api_registration_t *rp;
  u32 context = mp->context;
  uword i, j;
  int k;

  rp = vl_api_client_index_to_registration (mp->client_index);
  if (rp == 0)
    return;

  vec_foreach_index (i, lm->ifaces)
    {
      lannat_iface_t *iface = &lm->ifaces[i];
      for (k = 0; k < 2; k++)
	{
	  lannat_match_t *matches =
	    k == 0 ? iface->input_matches : iface->output_matches;
	  vec_foreach_index (j, matches)
	    {
	      REPLY_MACRO_DETAILS4_END (
		VL_API_REFLEXION_LANNAT_ATTACH_DETAILS, rp, context, ({
		  rmp->sw_if_index = (u32) i;
		  rmp->is_input = k == 0;
		  match_to_api (&rmp->match, &matches[j]);
		}));
	    }
	}
    }
}


static void
mark_rule_to_api (vl_api_reflexion_dscp_mark_rule_t *out,
		  const dscp_mark_rule_t *in)
{
  out->dst_form = in->dst_form;
  prefix_to_api (&out->prefix, &in->prefix);
  out->proto = in->proto;
  out->has_ports = in->has_ports;
  out->port_first = in->port_first;
  out->port_last = in->port_last;
  out->dscp = in->dscp;
}

static int
mark_rule_is_valid (const vl_api_reflexion_dscp_mark_rule_t *r)
{
  return prefix_is_valid (&r->prefix) && r->dscp <= 63
	 && (!r->has_ports || r->port_first <= r->port_last);
}

static void
vl_api_reflexion_dscp_mark_set_t_handler (
  vl_api_reflexion_dscp_mark_set_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_dscp_mark_set_reply_t *rmp;
  int rv = 0;
  lannat_iface_t *iface;
  u32 i;

  if (!sw_if_index_is_valid (lm, mp->sw_if_index))
    {
      rv = VNET_API_ERROR_INVALID_ARGUMENT;
      goto out;
    }
  iface = lannat_iface_get (lm, mp->sw_if_index);

  if (mp->is_add)
    {
      if (mp->count > LANNAT_MAX_ENTRIES)
	{
	  rv = VNET_API_ERROR_INVALID_ARGUMENT;
	  goto out;
	}
      for (i = 0; i < mp->count; i++)
	if (!mark_rule_is_valid (&mp->rules[i]))
	  {
	    rv = VNET_API_ERROR_INVALID_ARGUMENT;
	    goto out;
	  }
      /* The set carries the interface's whole list
	 and replaces it. */
      vec_reset_length (iface->mark_rules);
      for (i = 0; i < mp->count; i++)
	{
	  vl_api_reflexion_dscp_mark_rule_t *r = &mp->rules[i];
	  dscp_mark_rule_t *dst;
	  vec_add2 (iface->mark_rules, dst, 1);
	  dst->dst_form = r->dst_form;
	  prefix_from_api (&dst->prefix, &r->prefix);
	  dst->proto = r->proto;
	  dst->has_ports = r->has_ports;
	  dst->port_first = r->port_first;
	  dst->port_last = r->port_last;
	  dst->dscp = r->dscp;
	}
    }
  else
    {
      vec_reset_length (iface->mark_rules);
    }

  /* Enable only on the transition, for the same
     no-dedupe reason as the LAN NAT attach (F26):
     an empty list leaves the feature disabled, and
     a repeated set never stacks a second entry. */
  if (vec_len (iface->mark_rules) > 0 && !iface->mark_feature_enabled)
    {
      rv = vnet_feature_enable_disable ("ip4-unicast",
					"reflexion-dscp-mark",
					mp->sw_if_index, 1, 0, 0);
      if (rv != 0)
	rv = VNET_API_ERROR_INVALID_ARGUMENT;
      else
	iface->mark_feature_enabled = 1;
    }
  else if (vec_len (iface->mark_rules) == 0 && iface->mark_feature_enabled)
    {
      rv = vnet_feature_enable_disable ("ip4-unicast",
					"reflexion-dscp-mark",
					mp->sw_if_index, 0, 0, 0);
      if (rv != 0)
	rv = VNET_API_ERROR_INVALID_ARGUMENT;
      else
	iface->mark_feature_enabled = 0;
    }

out:
  REPLY_MACRO_END (VL_API_REFLEXION_DSCP_MARK_SET_REPLY);
}

static void
vl_api_reflexion_dscp_mark_dump_t_handler (
  vl_api_reflexion_dscp_mark_dump_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_dscp_mark_details_t *rmp;
  vl_api_registration_t *rp;
  u32 context = mp->context;
  uword i, j;

  rp = vl_api_client_index_to_registration (mp->client_index);
  if (rp == 0)
    return;

  vec_foreach_index (i, lm->ifaces)
    {
      lannat_iface_t *iface = &lm->ifaces[i];
      vec_foreach_index (j, iface->mark_rules)
	{
	  REPLY_MACRO_DETAILS4_END (
	    VL_API_REFLEXION_DSCP_MARK_DETAILS, rp, context, ({
	      rmp->sw_if_index = (u32) i;
	      mark_rule_to_api (&rmp->rule, &iface->mark_rules[j]);
	    }));
	}
    }
}


static void
vl_api_reflexion_local_control_set_t_handler (
  vl_api_reflexion_local_control_set_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_local_control_set_reply_t *rmp;
  int rv = 0;
  lannat_iface_t *iface;

  if (!sw_if_index_is_valid (lm, mp->sw_if_index))
    {
      rv = VNET_API_ERROR_INVALID_ARGUMENT;
      goto out;
    }
  iface = lannat_iface_get (lm, mp->sw_if_index);

  /* Enable only on the transition, for the same
     no-dedupe reason as the LAN NAT attach (F26): a
     repeated set never stacks a second arc entry, and
     one delete removes the feature whole. */
  if (mp->is_add && !iface->local_control_feature_enabled)
    {
      rv = vnet_feature_enable_disable ("ip4-unicast",
					"reflexion-local-control",
					mp->sw_if_index, 1, 0, 0);
      if (rv != 0)
	rv = VNET_API_ERROR_INVALID_ARGUMENT;
      else
	iface->local_control_feature_enabled = 1;
    }
  else if (!mp->is_add && iface->local_control_feature_enabled)
    {
      rv = vnet_feature_enable_disable ("ip4-unicast",
					"reflexion-local-control",
					mp->sw_if_index, 0, 0, 0);
      if (rv != 0)
	rv = VNET_API_ERROR_INVALID_ARGUMENT;
      else
	iface->local_control_feature_enabled = 0;
    }

out:
  REPLY_MACRO_END (VL_API_REFLEXION_LOCAL_CONTROL_SET_REPLY);
}

static void
vl_api_reflexion_local_control_dump_t_handler (
  vl_api_reflexion_local_control_dump_t *mp)
{
  lannat_main_t *lm = &lannat_main;
  vl_api_reflexion_local_control_details_t *rmp;
  vl_api_registration_t *rp;
  u32 context = mp->context;
  uword i;

  rp = vl_api_client_index_to_registration (mp->client_index);
  if (rp == 0)
    return;

  vec_foreach_index (i, lm->ifaces)
    {
      if (!lm->ifaces[i].local_control_feature_enabled)
	continue;
      REPLY_MACRO_DETAILS4_END (
	VL_API_REFLEXION_LOCAL_CONTROL_DETAILS, rp, context, ({
	  rmp->sw_if_index = (u32) i;
	}));
    }
}

/* The generated registration (setup_message_id_table),
   and the descriptor table on the versions whose
   vppapigen emits one separately (27.02; 26.06 folds
   everything into the .api.c). */
#include "reflexion_lannat.api.c"
#if __has_include("reflexion_lannat.api_desc.c")
#include "reflexion_lannat.api_desc.c"
#endif

static clib_error_t *
reflexion_lannat_api_init (vlib_main_t *vm)
{
  lannat_main_t *lm = &lannat_main;
  lm->msg_id_base = setup_message_id_table ();
  return 0;
}

VLIB_INIT_FUNCTION (reflexion_lannat_api_init);
