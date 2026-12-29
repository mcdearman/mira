use super::gpu::*;

fn module() -> (naga::Module, naga::valid::ModuleInfo) {
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    (module, info)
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
}

#[test]
fn the_cards_pass_translates_for_macs_windows_and_vulkan() {
    let (module, info) = module();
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
    let mut hlsl = String::new();
    let options = naga::back::hlsl::Options::default();
    for entry in ["pick", "lay_out", "pack"] {
        let stage = naga::back::hlsl::PipelineOptions {
            entry_point: Some((naga::ShaderStage::Compute, entry.into())),
        };
        let mut writer = naga::back::hlsl::Writer::new(&mut hlsl, &options, &stage);
        writer
            .write(&module, &info, None)
            .unwrap_or_else(|e| panic!("HLSL, for DirectX on Windows: {e}"));
    }
}
