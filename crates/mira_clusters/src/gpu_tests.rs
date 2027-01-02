use super::gpu::*;

fn module() -> (naga::Module, naga::valid::ModuleInfo) {
    module_of(SHADER)
}

fn module_of(source: &str) -> (naga::Module, naga::valid::ModuleInfo) {
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    (module, info)
}

/// Writes `entries` of `source` as SPIR-V, Metal and HLSL, the way wgpu would on each.
fn translates(source: &str, entries: &[&str]) {
    let (module, info) = module_of(source);
    for entry in entries {
        assert!(
            module.entry_points.iter().any(|e| e.name == *entry),
            "no entry point {entry}"
        );
    }
    naga::back::spv::write_vec(&module, &info, &naga::back::spv::Options::default(), None)
        .expect("SPIR-V, for Vulkan on Linux, Windows and Android");
    let pipeline = naga::back::msl::PipelineOptions::default();
    naga::back::msl::write_string(
        &module,
        &info,
        &naga::back::msl::Options::default(),
        &pipeline,
    )
    .expect("Metal, for Macs and iPhones");
    let options = naga::back::hlsl::Options::default();
    for entry in entries {
        let mut hlsl = String::new();
        let stage = naga::back::hlsl::PipelineOptions {
            entry_point: Some((naga::ShaderStage::Compute, (*entry).into())),
        };
        let mut writer = naga::back::hlsl::Writer::new(&mut hlsl, &options, &stage);
        writer
            .write(&module, &info, None)
            .unwrap_or_else(|e| panic!("HLSL, for DirectX on Windows: {e}"));
    }
}

fn size_of_struct(module: &naga::Module, name: &str) -> u32 {
    let (_, ty) = module
        .types
        .iter()
        .find(|(_, t)| t.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no {name}"));
    let mut layouter = naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).unwrap();
    match ty.inner {
        naga::TypeInner::Struct { span, .. } => span,
        _ => panic!("{name} is not a struct"),
    }
}

#[test]
fn the_cards_pass_is_valid_with_no_extra_features() {
    let (module, _) = module();
    for entry in ["pick", "lay_out", "pack"] {
        assert!(
            module.entry_points.iter().any(|e| e.name == entry),
            "no entry point {entry}"
        );
    }
}

#[test]
fn what_the_processor_writes_is_laid_out_as_the_card_reads_it() {
    let (module, _) = module();
    assert_eq!(
        size_of_struct(&module, "Cluster") as usize,
        std::mem::size_of::<GpuCluster>()
    );
    assert_eq!(
        size_of_struct(&module, "Group") as usize,
        std::mem::size_of::<GpuGroup>()
    );
    assert_eq!(
        size_of_struct(&module, "Work") as usize,
        std::mem::size_of::<GpuWork>()
    );
    assert_eq!(
        size_of_struct(&module, "View") as usize,
        std::mem::size_of::<GpuView>()
    );
    assert_eq!(
        size_of_struct(&module, "Draw") as usize,
        std::mem::size_of::<GpuDraw>()
    );
    assert_eq!(
        size_of_struct(&module, "Occlusion") as usize,
        std::mem::size_of::<GpuOcclusion>()
    );
}

#[test]
fn the_cards_pass_translates_for_macs_windows_and_vulkan() {
    translates(SHADER, &["pick", "lay_out", "pack"]);
}

#[test]
fn the_depth_pyramid_translates_for_macs_windows_and_vulkan() {
    translates(
        DEPTH_PYRAMID,
        &[
            "first_reversed",
            "first_ordinary",
            "first_reversed_samples",
            "first_ordinary_samples",
            "down_reversed",
            "down_ordinary",
        ],
    );
}

#[test]
fn the_occlusion_test_can_be_used_on_its_own() {
    // What another pass (the lighting's, say) would write around it: the test and a caller.
    let source = format!(
        "{OCCLUSION}
@group(0) @binding(0) var pyramid: texture_2d<f32>;
@group(0) @binding(1) var<uniform> occlusion: Occlusion;
@group(0) @binding(2) var<storage, read_write> out: array<u32>;
@compute @workgroup_size(1)
fn main() {{
    out[0] = u32(occluded(pyramid, occlusion, vec3<f32>(0.0), 1.0));
}}
"
    );
    translates(&source, &["main"]);
}
