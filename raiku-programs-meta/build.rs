use serde_json;

trait ValueExt {
    fn get_str(&self, pattern: &str) -> &str;
    fn get_array(&self, pattern: &str) -> &[serde_json::Value];
}

impl ValueExt for serde_json::Value {
    fn get_str(&self, pattern: &str) -> &str {
        self.pointer(pattern).unwrap().as_str().unwrap()
    }

    fn get_array(&self, pattern: &str) -> &[serde_json::Value] {
        self.pointer(pattern).unwrap().as_array().unwrap()
    }
}

fn module_from_description(desc: &serde_json::Value, output: &mut String) {
    let name = desc.get_str("/name");
    let discriminator = desc.get_array("/discriminator");

    output.push_str(&format!("    pub mod {name} {{\n"));
    output.push_str(&format!("      pub const DISCRIMINATOR: [u8; 8] = ["));

    for (i, byte) in discriminator.into_iter().enumerate() {
        if i > 0 {
            output.push_str(", ");
        }
        output.push_str(&format!("{}", byte.as_number().unwrap()));
    }
    output.push_str("];\n");
    output.push_str("    }\n");
}

fn process_idl(idl: &[u8], output: &mut String) {
    let val: serde_json::Value = serde_json::from_slice(idl).unwrap();

    let name = val.get_str("/metadata/name");
    let addr = val.get_str("/address");

    output.push_str(&format!("pub mod {name} {{\n"));
    output.push_str(&format!("  pub const PROGRAM_ID: &str = {addr:?};\n"));

    output.push_str(&format!("  pub mod instructions {{\n"));
    for instruction in val.get_array("/instructions") {
        module_from_description(instruction, output);
    }
    output.push_str("  }\n");

    output.push_str(&format!("  pub mod accounts {{\n"));
    for account in val.get_array("/accounts") {
        module_from_description(account, output);
    }
    output.push_str("  }\n");

    output.push_str("}\n");
}

fn main() {
    let mut out = "#![allow(non_snake_case)]\n".to_owned();

    let rel_idl_path = "../idl";

    println!("cargo::rerun-if-changed={rel_idl_path}");

    for idl in std::fs::read_dir(rel_idl_path)
        .unwrap()
        .map(|res| res.map(|e| e.path()))
        .collect::<Result<Vec<_>, std::io::Error>>()
        .unwrap()
    {
        let idl = idl.to_str().unwrap();
        println!("cargo::rerun-if-changed={idl}");
        process_idl(&std::fs::read(idl).unwrap(), &mut out);
    }

    std::fs::write("src/lib.rs", format!("{}", out)).unwrap();
}
