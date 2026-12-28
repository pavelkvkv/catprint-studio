//! Embeds the repository build number into the binary so the updater can
//! compare `X.Y.Z+N` release tags with the running build.

fn main() {
    println!("cargo:rerun-if-changed=../BUILD_NUMBER");
    let build = match std::fs::read_to_string("../BUILD_NUMBER") {
        Ok(text) => match text.trim().parse::<u64>() {
            Ok(value) => value,
            Err(err) => {
                println!(
                    "cargo:warning=BUILD_NUMBER не является целым числом ({err}); используется 0"
                );
                0
            }
        },
        Err(err) => {
            println!("cargo:warning=не удалось прочитать BUILD_NUMBER ({err}); используется 0");
            0
        }
    };
    println!("cargo:rustc-env=CATPRINT_BUILD_NUMBER={build}");
}
