#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| libakaza::broken_data::check("char_ngram", data));
