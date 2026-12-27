// SPDX-License-Identifier: MIT OR GPL-2.0-or-later
/*
 * reflexion_punt: tcx/ingress punt ahead of cradle's
 * cradle_tc (findings F68/F74/F76, open item ED-02).
 *
 * cradle's TC L3 stage FIB-looks-up every IP packet and
 * has no multicast/ND/local-delivery punt: with a
 * forwarding default route installed, solicited-node
 * NS, RA, MLD and IPv4 multicast/broadcast are
 * forwarded toward the WAN nexthop instead of reaching
 * the kernel stack (tranche 27), and bridge-SVI
 * unicast/ARP is consumed by the L2 stage before
 * kernel local delivery (tranche 31, F74). The clsact
 * flower workaround (patch 199) never ran: tcx
 * ingress executes before clsact filters (tranche 29,
 * bpftool-measured). This program attaches at
 * LinkOrder::first() on every cradle port and bridge
 * SVI; TCX_PASS (0) ends the tcx chain and hands the
 * frame to the kernel stack, TCX_NEXT (-1) continues
 * to cradle_tc. Tranche 30 proved the core shape live
 * (order, cold ND, no WAN emission, unicast
 * unregressed) with the punt5 predicate; the
 * local-address map below is the tranche-31 design
 * extension for VLAN/SVI local unicast and is
 * live-unproven until the next tranche.
 *
 * Predicate (punt = return 0):
 *   - L2 broadcast destination (ff:ff:ff:ff:ff:ff),
 *     which also covers subnet-directed broadcast and
 *     DHCP discovery on the wire;
 *   - ARP (ethertype 0x0806);
 *   - IPv6 multicast destination (ff00::/8: ND, RA,
 *     MLD), link-local destination (fe80::/10: NA and
 *     other link-local control traffic to this host),
 *     and ICMPv6 NS/NA (types 135/136) to any
 *     destination. ICMPv6 in general is deliberately
 *     NOT punted: echo and errors to forwarded
 *     addresses stay on the datapath;
 *   - IPv4 multicast destination (224.0.0.0/4) and
 *     limited broadcast (255.255.255.255);
 *   - destination MAC in the local_macs map: bridge
 *     SVI MACs only. cradle's datapath is per-port
 *     L2/L3 exclusive (PORT_F_L2 wins in both the TC
 *     and XDP dispatch, pinned-object disassembly,
 *     tranche 32): a bridge member frame addressed
 *     to the SVI MAC with a remote destination IP
 *     (IRB transit) is L2-switched/flooded and never
 *     reaches the L3 FIB, so it must punt to the
 *     kernel bridge for local delivery and VRF
 *     forwarding. Routed-port MACs are not in this
 *     map (it punts every ethertype); they live in
 *     routed_macs below, which punts IPv4 only;
 *   - IPv4 whose destination MAC is in the
 *     routed_macs map (F76): a routed cradle port's
 *     own MAC. cradle eBPF forwarding bypasses
 *     netfilter, so NAT/firewall/LAN-NAT rendered
 *     into the host nftables table never saw the
 *     traffic (tranche 35: untranslated egress, deny
 *     passed). Punting every routed-port IPv4 frame
 *     to the kernel stack puts it through the fwd
 *     VRF, nftables and tc exactly as the kernel
 *     plane does; tranche 36 proved the shape live
 *     (masquerade, LAN-NAT both ways, fragment/ICMP
 *     error, QoS HTB and DSCP marking, steering
 *     priority/swap, bridge regression). IPv6 routed
 *     transit deliberately stays on cradle: its DIA,
 *     multilink and cold-ND legs are live-proved
 *     there and no IPv6 nft hybrid is rendered.
 *     Load-balancing distribution over the punted
 *     IPv4 path did not disperse in tranche 36
 *     (single egress) and is disclosed, not claimed;
 *   - destination in the local_addrs map: this host's
 *     own addresses (plan-static plus runtime-collected
 *     at converge time), keyed as 16 bytes — IPv6 as
 *     itself, IPv4 as the v4-mapped form
 *     ::ffff:a.b.c.d — so SVI/port/VLAN local unicast
 *     reaches kernel local delivery.
 * Everything else, including unparseable/short frames,
 * continues to cradle_tc (fail toward the datapath,
 * never toward silently swallowing forwarded traffic;
 * a punt miss is the pre-existing F68 behaviour, a
 * punt hit on forwarded traffic would be a new
 * blackhole).
 *
 * VLAN: one 802.1Q/802.1ad tag and QinQ (two tags)
 * are parsed; deeper stacks continue to cradle_tc.
 * The L2 broadcast test reads the destination MAC
 * before any tag, so tagged broadcast still punts.
 *
 * Build: scripts/build-cradle-punt.sh (clang -target
 * bpf). The generated object is committed and embedded
 * in the agent; --check regenerates and compares.
 * License: the kernel license string is the
 * GPL-compatible "Dual MIT/GPL" (SPDX MIT OR
 * GPL-2.0-or-later), required for the helpers used;
 * see LICENSING.md. The agent around it stays
 * AGPL-3.0-or-later.
 */

typedef unsigned char __u8;
typedef unsigned short __u16;
typedef unsigned int __u32;
typedef unsigned long long __u64;

#define SEC(name) __attribute__((section(name), used))
#define __uint(name, val) int (*name)[val]
#define __type(name, val) typeof(val) *name

struct __sk_buff {
	__u32 len;
};

/* Local-address set: 16-byte key (IPv6, or IPv4 as
 * ::ffff:a.b.c.d), value unused. Sized for every port
 * and SVI address of a large edge; the agent refuses
 * by name past this instead of truncating silently. */
struct local_key {
	__u8 addr[16];
};
struct {
	__uint(type, 1); /* BPF_MAP_TYPE_HASH */
	__uint(max_entries, 1024);
	__type(key, struct local_key);
	__type(value, __u8);
} local_addrs SEC(".maps");

/* Bridge SVI MAC set: 6-byte key, value unused. */
struct mac_key {
	__u8 mac[6];
};
struct {
	__uint(type, 1); /* BPF_MAP_TYPE_HASH */
	__uint(max_entries, 256);
	__type(key, struct mac_key);
	__type(value, __u8);
} local_macs SEC(".maps");

/* Routed-port MAC set (F76): 6-byte key, value
 * unused. IPv4 addressed to one of these MACs punts
 * to the kernel stack (see the predicate note). */
struct {
	__uint(type, 1); /* BPF_MAP_TYPE_HASH */
	__uint(max_entries, 256);
	__type(key, struct mac_key);
	__type(value, __u8);
} routed_macs SEC(".maps");

static long (*bpf_map_lookup_elem)(void *map, const void *key) = (void *)1;
static long (*bpf_skb_load_bytes)(void *skb, __u32 off, void *to, __u32 len) =
	(void *)26;

#define TCX_PASS 0
#define TCX_NEXT (-1)

static __u16 load_be16(struct __sk_buff *skb, __u32 off, int *ok)
{
	__u16 raw;
	if (bpf_skb_load_bytes(skb, off, &raw, 2)) {
		*ok = 0;
		return 0;
	}
	/* skb bytes are network order; raw holds them in
	 * host order on a little-endian load. */
	return (__u16)((raw >> 8) | (raw << 8));
}

SEC("classifier")
int reflexion_punt(struct __sk_buff *skb)
{
	/* L2 broadcast destination punts before any
	 * ethertype/VLAN parse. */
	__u8 mac[6];
	int have_mac = !bpf_skb_load_bytes(skb, 0, mac, 6);
	if (have_mac) {
		if (mac[0] == 0xff && mac[1] == 0xff && mac[2] == 0xff &&
		    mac[3] == 0xff && mac[4] == 0xff && mac[5] == 0xff)
			return TCX_PASS;
		/* SVI MAC destination (IRB transit and SVI
		 * unicast alike): before any VLAN parse, so
		 * tagged SVI traffic punts too. */
		struct mac_key mkey = {};
		__builtin_memcpy(mkey.mac, mac, 6);
		if (bpf_map_lookup_elem(&local_macs, &mkey))
			return TCX_PASS;
	}

	int ok = 1;
	__u16 ethertype = load_be16(skb, 12, &ok);
	if (!ok)
		return TCX_NEXT;
	__u32 off = 14;
	/* Single VLAN tag, then QinQ's second tag. */
	for (int tag = 0; tag < 2; tag++) {
		if (ethertype != 0x8100 && ethertype != 0x88a8)
			break;
		ethertype = load_be16(skb, off + 2, &ok);
		if (!ok)
			return TCX_NEXT;
		off += 4;
	}

	if (ethertype == 0x0806) /* ARP */
		return TCX_PASS;

	if (ethertype == 0x86dd) { /* IPv6 */
		struct local_key key = {};
		if (!bpf_skb_load_bytes(skb, off + 24, key.addr, 16)) {
			if (key.addr[0] == 0xff) /* multicast */
				return TCX_PASS;
			if (key.addr[0] == 0xfe &&
			    (key.addr[1] & 0xc0) == 0x80) /* link-local */
				return TCX_PASS;
			if (bpf_map_lookup_elem(&local_addrs, &key))
				return TCX_PASS;
		}
		/* NS/NA to any destination (the punt5
		 * extension tranche 30 proved necessary:
		 * NA unicast to a global address was
		 * consumed by cradle_tc). Extension
		 * headers are not walked: ND on the wire
		 * carries next-header 58 directly, and a
		 * punt miss here is the old behaviour. */
		__u8 next_header, type;
		if (!bpf_skb_load_bytes(skb, off + 6, &next_header, 1) &&
		    next_header == 58 &&
		    !bpf_skb_load_bytes(skb, off + 40, &type, 1) &&
		    (type == 135 || type == 136))
			return TCX_PASS;
		return TCX_NEXT;
	}

	if (ethertype == 0x0800) { /* IPv4 */
		/* F76: routed-port IPv4 punts whole to
		 * the kernel stack (nftables/tc/fwd VRF),
		 * before any destination test: forwarded
		 * and local IPv4 alike must traverse
		 * netfilter, and the local-address test
		 * below would only catch the latter. */
		if (have_mac) {
			struct mac_key rkey = {};
			__builtin_memcpy(rkey.mac, mac, 6);
			if (bpf_map_lookup_elem(&routed_macs, &rkey))
				return TCX_PASS;
		}
		__u8 dst[4];
		if (bpf_skb_load_bytes(skb, off + 16, dst, 4))
			return TCX_NEXT;
		if ((dst[0] & 0xf0) == 0xe0) /* multicast */
			return TCX_PASS;
		if (dst[0] == 255 && dst[1] == 255 && dst[2] == 255 &&
		    dst[3] == 255) /* limited broadcast */
			return TCX_PASS;
		struct local_key key = {};
		key.addr[10] = 0xff;
		key.addr[11] = 0xff;
		key.addr[12] = dst[0];
		key.addr[13] = dst[1];
		key.addr[14] = dst[2];
		key.addr[15] = dst[3];
		if (bpf_map_lookup_elem(&local_addrs, &key))
			return TCX_PASS;
		return TCX_NEXT;
	}

	return TCX_NEXT;
}

char LICENSE[] SEC("license") = "Dual MIT/GPL";
