// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: HashAB, la firma que el iPod nano 6G y 7G exigen en `iTunesCDB` (en `mhbd +0xAB`) y en
//! `Locations.itdb.cbk`. Implementación en C de Dylan Staley (`dstaley/hashab`, dominio público), compilada desde
//! `vendor/hashab` por `build.rs`. Este crate solo envuelve esa función de C (por eso permite `unsafe`).
#![allow(unsafe_code)]

unsafe extern "C" {
    fn calcHashAB(target: *mut u8, sha1: *const u8, uuid: *const u8, rnd_bytes: *const u8);
}

/// Los 23 bytes "aleatorios" de la firma; el firmware no los comprueba (iOpenPod y hashab usan un valor fijo).
pub const RANDOM: &[u8; 23] = b"ABCDEFGHIJKLMNOPQRSTUVW";

/// La firma HashAB (57 bytes) de un SHA-1 con el identificador (FireWire GUID, 8 bytes) del iPod.
pub fn sign(sha1: &[u8; 20], uuid: &[u8; 8]) -> [u8; 57] {
    let mut out = [0u8; 57];
    // SAFETY: los punteros apuntan a búferes del tamaño que pide calcHashAB (57, 20, 8 y 23 bytes).
    unsafe {
        calcHashAB(
            out.as_mut_ptr(),
            sha1.as_ptr(),
            uuid.as_ptr(),
            RANDOM.as_ptr(),
        )
    };
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn igual_que_los_datos_de_referencia_de_hashab() {
        let casos = [
            (
                "915dd7203086aeea302740e97febb7aefa9ca9f1",
                "f832c65917da6785",
                "030056d7474d4843465449bd444266eb516bf4552726b94169d1424c4f433a8208fc5345e34507c3fe4a8f4e8a5052664515aad30e4b195c57",
            ),
            (
                "6a1e089e993ea643ac8a03732d65d70fb49ab2be",
                "0f78bc1413025880",
                "03005643474d48e7465449104442732251aebf554cbd08415bf5a14c4f43d6ad37e853c84145b182034a724e5b505226158c73bf284bdeb757",
            ),
            (
                "91e301635017bee75e2c603ddf6513dc8d3230f5",
                "a9a79ad5c49c8e17",
                "030056e0474d4865465449da4442081551880e5512e05341db5db54c4f431cd9e18a538806458afbb74ac94eac505290473f53250f4be0be57",
            ),
            (
                "b0701b04c0b46dcbc8f488b0e075d54ecfa73277",
                "397a06be88415bd9",
                "03005620474d48af465449914442f6225177fa55330d0a410d2d254c4f437b1d1a3253be5845be83274af94e6c505225768bdbfffd4b0f7057",
            ),
            (
                "1a98e53fd5dd47a9c84af12d091ecf76c1f270f9",
                "05249e5de1935cc1",
                "03005627474d4883465449bd44421ed1513fac551dd858418e59794c4f4331ce035453cdca45be50244a704efe505286c2209121c64b802d57",
            ),
        ];
        for (sha1, uuid, esperado) in casos {
            let sha1: [u8; 20] = hex(sha1).try_into().unwrap();
            let uuid: [u8; 8] = hex(uuid).try_into().unwrap();
            assert_eq!(sign(&sha1, &uuid).to_vec(), hex(esperado));
        }
    }
}
