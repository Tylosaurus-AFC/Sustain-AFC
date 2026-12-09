// Sustain300e: HashAB (iPod nano 6G/7G), código C de dstaley/hashab (dominio público, vendor/hashab/LICENSE).
fn main() {
    let files = [
        "calcHashAB.c",
        "cipher.c",
        "cipher_tables.c",
        "edonr.c",
        "expand.c",
        "hash.c",
        "reduce.c",
    ];
    let mut build = cc::Build::new();
    for file in files {
        build.file(format!("vendor/hashab/{file}"));
        println!("cargo:rerun-if-changed=vendor/hashab/{file}");
    }
    build
        .include("vendor/hashab")
        .opt_level(2)
        .warnings(false)
        .compile("hashab");
}
