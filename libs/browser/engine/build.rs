use std::{env, fs, io, path::PathBuf};

use adblock::{
    Engine, FilterSet,
    lists::{ParseOptions, RuleTypes},
};

fn main() -> io::Result<()> {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo::rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
    // The packager supplies the lists. Cargo checks can run offline without them.
    println!("cargo::rerun-if-env-changed=KODOSI_BROWSER_FILTER_LISTS");
    let mut rules = FilterSet::new(false);
    if let Some(paths) = env::var_os("KODOSI_BROWSER_FILTER_LISTS") {
        let options = ParseOptions {
            rule_types: RuleTypes::NetworkOnly,
            ..Default::default()
        };
        for path in env::split_paths(&paths) {
            println!("cargo::rerun-if-changed={}", path.display());
            rules.add_filter_list(fs::read_to_string(path)?, options);
        }
    }
    let target =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("no OUT_DIR"))?);
    fs::write(
        target.join("filters.dat"),
        Engine::new_with_filter_set(rules).serialize(),
    )
}
