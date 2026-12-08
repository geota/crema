//! Foreign recipe documents, through the same entry point as the corpus test.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| de1_domain::recipe_import::fuzz_import(data));
