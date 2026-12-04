// SPDX-License-Identifier: AGPL-3.0-or-later
//! Generates the binary-API bindings from `reflexion_fwabf.api`
//! into `OUT_DIR/src/`, the same way the `vpp-plugin` crate's
//! example plugin does, and compiles the C shim (`src/shim.c`)
//! that bridges the FIB/DPO/ACL pieces the `vpp-plugin`
//! crate's bindings do not cover (D3).
//!
//! Both the `vpp-plugin` dependency and the shim bind against
//! the VPP headers found on the C compiler's include path at
//! build time; see this crate's README for the environment the
//! build expects. The `cc` crate honours the same `CFLAGS`
//! environment variable as the bindgen run, so one setting
//! steers both.

use std::{env, path::PathBuf};

fn main() {
    let output_dir = PathBuf::from(env::var("OUT_DIR").unwrap()).join("src");
    vpp_plugin_api_gen::Builder::new("reflexion_fwabf.api", &output_dir.to_string_lossy())
        .expect("unable to generate API binding")
        .generate()
        .expect("unable to generate API binding");
    println!("cargo:rerun-if-changed=reflexion_fwabf.api");

    cc::Build::new().file("src/shim.c").compile("fwabf_shim");
    println!("cargo:rerun-if-changed=src/shim.c");
}
