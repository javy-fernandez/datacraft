// DataCraft: the font atlas, whose texels hold a coverage for each of red, green and blue.
// Compiled after `egui.wgsl`, behind `enable dual_source_blending;`.

struct TextOutput {
    @location(0) @blend_src(0) color: vec4<f32>,
    @location(0) @blend_src(1) coverage: vec4<f32>,
}

@fragment
fn fs_main_text(in: VertexOutput) -> TextOutput {
    let texel = sample_texture(in);
    var out: TextOutput;
    out.color = in.color * texel;
    if r_locals.dithering == 1 {
        out.color = vec4<f32>(dither_interleaved(out.color.rgb, 256.0, in.position), out.color.a);
    }
    out.coverage = in.color.a * texel;
    return out;
}
