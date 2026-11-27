// Katman birleştirme.
//
// Tam ekran üçgen çizilir; her tuval pikseli için katmanın ters dönüşümü ile katman içi
// konum bulunur, kaynak örneklenir ve arka planla (dst) karıştırılır. Tuval ön-çarpılmış
// (premultiplied) alfa tutar; kaynak dokular düz (straight) alfadır.

struct Layer {
    inv0: vec4<f32>,    // ters dönüşüm satır 0: local.x = (a*px + b*py + c) / w
    inv1: vec4<f32>,    // ters dönüşüm satır 1
    size: vec4<f32>,    // katman boyutu (w, h), tuval boyutu (w, h)
    crop: vec4<f32>,    // sol, üst, sağ, alt (0..1)
    color: vec4<f32>,   // düz renk (mod 1/2)
    params: vec4<f32>,  // opaklık, karışım modu, köşe yarıçapı (katman px), mod
    flags: vec4<f32>,   // yatay çevir, dikey çevir, döndürme (0..3), yumuşatma (px)
    extra: vec4<f32>,   // maske var mı, doğrusal ışık
    inv2: vec4<f32>,    // perspektif satırı: w = g*px + h*py + i (afin: 0, 0, 1)
    style: vec4<f32>,   // elips (0/1), kenarlık kalınlığı (katman px), gölge bulanıklığı, ışıma yarıçapı (katman px)
    border_color: vec4<f32>,
    shadow_color: vec4<f32>, // düz renk, a = opaklık (0 = gölge yok)
    shadow_off: vec4<f32>,   // gölge kayması (çıktı px), -, -
    glow_color: vec4<f32>,   // düz renk, a = güç (0 = ışıma yok)
};

@group(0) @binding(0) var<uniform> L: Layer;
@group(1) @binding(0) var src_tex: texture_2d<f32>;
@group(1) @binding(1) var dst_tex: texture_2d<f32>;
@group(1) @binding(2) var samp: sampler;
@group(1) @binding(3) var mask_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: VsOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return o;
}

fn blend_channel(mode: i32, s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 1: { return s * d; }
        case 2: { return 1.0 - (1.0 - s) * (1.0 - d); }
        case 3: {
            let lo = 2.0 * s * d;
            let hi = 1.0 - 2.0 * (1.0 - s) * (1.0 - d);
            return select(hi, lo, d < vec3<f32>(0.5));
        }
        case 4: { return min(s + d, vec3<f32>(1.0)); }
        case 5: { return min(s, d); }
        case 6: { return max(s, d); }
        default: { return s; }
    }
}

// Yuvarlatılmış dikdörtgen işaretli mesafe (içeride negatif).
fn sd_round_rect(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let rr = min(r, min(half.x, half.y));
    let q = abs(p) - (half - vec2<f32>(rr));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - rr;
}

fn srgb_to_lin(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn rotate_uv(uv: vec2<f32>, rot: i32) -> vec2<f32> {
    switch rot {
        case 1: { return vec2<f32>(uv.y, 1.0 - uv.x); }
        case 2: { return vec2<f32>(1.0 - uv.x, 1.0 - uv.y); }
        case 3: { return vec2<f32>(1.0 - uv.y, uv.x); }
        default: { return uv; }
    }
}

fn to_local(p: vec2<f32>) -> vec2<f32> {
    let h = vec3<f32>(p, 1.0);
    let w = dot(L.inv2.xyz, h);
    let ws = select(w, 1e-6, abs(w) < 1e-6);
    return vec2<f32>(dot(L.inv0.xyz, h), dot(L.inv1.xyz, h)) / ws;
}

// Elips işaretli mesafesine yaklaşım (içeride negatif).
fn sd_ellipse(p: vec2<f32>, r: vec2<f32>) -> f32 {
    let rr = max(r, vec2<f32>(1e-3));
    let k0 = length(p / rr);
    let k1 = length(p / (rr * rr));
    return select(k0 * (k0 - 1.0) / k1, -min(rr.x, rr.y), k1 < 1e-6);
}

// Katmanın görünür şekli (kırpılmış dikdörtgen / yuvarlatılmış / elips).
fn shape_sd(local: vec2<f32>) -> f32 {
    let size = L.size.xy;
    let lo = vec2<f32>(L.crop.x, L.crop.y) * size;
    let hi = size - vec2<f32>(L.crop.z, L.crop.w) * size;
    let center = (lo + hi) * 0.5;
    let half = max((hi - lo) * 0.5, vec2<f32>(0.0));
    if (L.style.x > 0.5) {
        return sd_ellipse(local - center, half);
    }
    return sd_round_rect(local - center, half, L.params.z);
}

fn tex_uv_of(local: vec2<f32>) -> vec2<f32> {
    var uv = local / max(L.size.xy, vec2<f32>(1.0));
    if (L.flags.x > 0.5) { uv.x = 1.0 - uv.x; }
    if (L.flags.y > 0.5) { uv.y = 1.0 - uv.y; }
    return rotate_uv(uv, i32(L.flags.z + 0.5));
}

// Bir katman noktasındaki örtme (şekil × içerik alfası). Gölge ve ışıma için.
fn alpha_at(local: vec2<f32>, fw: f32, mode: i32) -> f32 {
    let sd = shape_sd(local);
    var cov = clamp(0.5 - sd / fw, 0.0, 1.0);
    if (L.flags.w > 0.0) {
        cov = clamp(-sd / L.flags.w + 0.5, 0.0, 1.0) * cov;
    }
    if (mode == 1) {
        return cov * L.color.a;
    }
    return cov * textureSampleLevel(src_tex, samp, tex_uv_of(local), 0.0).a;
}

// Diskte 16 örnekli ortalama alfa (yumuşak gölge / ışıma).
fn halo(center: vec2<f32>, radius: f32, fw: f32, mode: i32) -> f32 {
    if (radius < 0.5) {
        return alpha_at(center, fw, mode);
    }
    var acc = 0.0;
    for (var k = 0; k < 16; k = k + 1) {
        let fk = f32(k);
        let r = radius * sqrt((fk + 0.5) / 16.0);
        let a = fk * 2.39996323;
        acc = acc + alpha_at(center + vec2<f32>(cos(a), sin(a)) * r, fw, mode);
    }
    return acc / 16.0;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let px = in.pos.xy;
    let dst = textureLoad(dst_tex, vec2<i32>(px), 0);

    let local = to_local(px);
    let size = L.size.xy;
    let opacity = L.params.x;
    let mode_blend = i32(L.params.y + 0.5);
    let mode = i32(L.params.w + 0.5);
    let feather = L.flags.w;
    let linear = L.extra.y > 0.5;

    // Görünür şekil (kırpma, köşe yuvarlama veya elips)
    let sd = shape_sd(local);
    // Ekran pikseli başına katman pikseli (kenar yumuşatma için)
    let fw = max(fwidth(sd), 1e-4);
    var coverage = clamp(0.5 - sd / fw, 0.0, 1.0);
    if (feather > 0.0) {
        coverage = clamp(-sd / feather + 0.5, 0.0, 1.0) * coverage;
    }

    let uv = local / max(size, vec2<f32>(1.0));
    let mask_sample = textureSampleLevel(mask_tex, samp, uv, 0.0).a;
    if (L.extra.x > 0.5) {
        coverage = coverage * mask_sample;
    }
    let tex_uv = tex_uv_of(local);
    let screen_uv = px / max(L.size.zw, vec2<f32>(1.0));
    let tex_sample = textureSampleLevel(src_tex, samp, tex_uv, 0.0);
    let screen_sample = textureSampleLevel(src_tex, samp, screen_uv, 0.0);

    var s = vec4<f32>(0.0);
    switch mode {
        // Doku
        case 0: {
            s = tex_sample;
            if (linear) { s = vec4<f32>(srgb_to_lin(s.rgb), s.a); }
            s.a = s.a * coverage;
        }
        // Düz renk
        case 1: {
            s = L.color;
            if (linear) { s = vec4<f32>(srgb_to_lin(s.rgb), s.a); }
            s.a = s.a * coverage;
        }
        // Spot ışığı: dikdörtgen dışı karartılır
        case 2: { s = L.color; s.a = s.a * (1.0 - coverage); }
        // Ekran uzayında örneklenen, katman şekliyle maskelenen doku (bulanıklaştırma alanı)
        case 3: { s = screen_sample; s.a = s.a * coverage; }
        // Ön-çarpılmış tam tuval dokusu (geçiş sonuçları, alt kompozisyonlar)
        case 4: {
            let p = textureLoad(src_tex, vec2<i32>(px), 0) * opacity;
            return p + dst * (1.0 - p.a);
        }
        // Ön-çarpılmış doku katman uzayında (iç içe sekans)
        case 5: {
            s = tex_sample;
            if (s.a > 1e-5) { s = vec4<f32>(s.rgb / s.a, s.a); }
            s.a = s.a * coverage;
        }
        // Ayarlama: efektli tuval (düz alfa, ekran uzayı) şekil/maske/opaklıkla karıştırılır
        case 6: {
            let f = textureLoad(src_tex, vec2<i32>(px), 0);
            var rgb = f.rgb;
            if (linear) { rgb = srgb_to_lin(rgb); }
            let fp = vec4<f32>(rgb * f.a, f.a);
            return mix(dst, fp, clamp(opacity * coverage, 0.0, 1.0));
        }
        default: {}
    }

    // Kenarlık: pozitif kalınlık şeklin içine, negatif kalınlık dışına doğru halka
    let bw = L.style.y;
    if (bw != 0.0 && (mode == 0 || mode == 1 || mode == 5)) {
        var ring = 0.0;
        if (bw > 0.0) {
            let inner = clamp(0.5 - (sd + bw) / fw, 0.0, 1.0);
            ring = max(coverage - inner, 0.0);
        } else {
            let outer = clamp(0.5 - (sd + bw) / fw, 0.0, 1.0);
            ring = max(outer - coverage, 0.0);
        }
        ring = ring * L.border_color.a;
        var bc = L.border_color.rgb;
        if (linear) { bc = srgb_to_lin(bc); }
        let out_a = ring + s.a * (1.0 - ring);
        if (out_a > 1e-5) {
            s = vec4<f32>((bc * ring + s.rgb * s.a * (1.0 - ring)) / out_a, out_a);
        }
    }

    // Gölge ve ışıma: katmanın altına, içerik alfasını izleyerek
    var base = dst;
    let styled = mode == 0 || mode == 1 || mode == 5;
    if (styled && L.shadow_color.a > 0.0) {
        let sl = to_local(px - L.shadow_off.xy);
        let a = halo(sl, L.style.z, fw, mode) * L.shadow_color.a * opacity;
        var c = L.shadow_color.rgb;
        if (linear) { c = srgb_to_lin(c); }
        base = vec4<f32>(c * a, a) + base * (1.0 - a);
    }
    if (styled && L.glow_color.a > 0.0) {
        let a = clamp(halo(local, L.style.w, fw, mode) * L.glow_color.a, 0.0, 1.0) * opacity;
        var c = L.glow_color.rgb;
        if (linear) { c = srgb_to_lin(c); }
        base = vec4<f32>(c * a, a) + base * (1.0 - a);
    }

    s.a = clamp(s.a * opacity, 0.0, 1.0);
    if (s.a <= 0.0) {
        return base;
    }

    if (mode_blend == 0) {
        let sp = vec4<f32>(s.rgb * s.a, s.a);
        return sp + base * (1.0 - s.a);
    }
    // W3C karışım formülü (ön-çarpılmış)
    let da = base.a;
    let d_straight = select(vec3<f32>(0.0), base.rgb / da, da > 1e-5);
    let b = blend_channel(mode_blend, s.rgb, d_straight);
    let rgb = s.rgb * s.a * (1.0 - da) + base.rgb * (1.0 - s.a) + s.a * da * b;
    return vec4<f32>(rgb, s.a + da * (1.0 - s.a));
}
