// The host's underlay: a picture of what is behind a transparent surface.
// `fill` puts it in the scene with no coverage (alpha 0) so glass refracts it;
// `unlay`, blended as dst - src * (1 - dst.a), takes it back out of the
// presented frame wherever nothing covers it. The picture has the size of the
// surface in pixels.

@group(0) @binding(0) var img: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4f {
    let c = vec2f(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4f(c * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let d = vec2i(textureDimensions(img)) - 1;
    let c = textureLoad(img, clamp(vec2i(pos.xy), vec2i(0), d), 0).rgb;
    return vec4f(c, 0.0);
}
