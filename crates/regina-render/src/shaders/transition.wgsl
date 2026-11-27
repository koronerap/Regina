// Geçişler: iki ön-çarpılmış tam tuval dokusunu (A = çıkan, B = giren) birleştirir.

struct Transition {
    params: vec4<f32>, // tür, ilerleme (0..1), tuval genişliği, tuval yüksekliği
};

@group(0) @binding(0) var<uniform> T: Transition;
@group(1) @binding(0) var a_tex: texture_2d<f32>;
@group(1) @binding(1) var b_tex: texture_2d<f32>;
@group(1) @binding(2) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: VsOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

fn sa(uv: vec2<f32>) -> vec4<f32> {
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(a_tex, samp, uv, 0.0);
}

fn sb(uv: vec2<f32>) -> vec4<f32> {
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(b_tex, samp, uv, 0.0);
}

fn over(top: vec4<f32>, bottom: vec4<f32>) -> vec4<f32> {
    return top + bottom * (1.0 - top.a);
}

fn ease(x: f32) -> f32 {
    return x * x * (3.0 - 2.0 * x);
}

fn blurred(uv: vec2<f32>, amount: f32, use_b: bool) -> vec4<f32> {
    let texel = vec2<f32>(1.0 / T.params.z, 1.0 / T.params.w);
    let r = amount * 24.0;
    var acc = vec4<f32>(0.0);
    var n = 0.0;
    for (var y = -2; y <= 2; y = y + 1) {
        for (var x = -2; x <= 2; x = x + 1) {
            let o = vec2<f32>(f32(x), f32(y)) * texel * r * 0.5;
            if (use_b) { acc = acc + sb(uv + o); } else { acc = acc + sa(uv + o); }
            n = n + 1.0;
        }
    }
    return acc / n;
}

fn rot_uv(uv: vec2<f32>, ang: f32, scale: f32, aspect: f32) -> vec2<f32> {
    var d = uv - vec2<f32>(0.5);
    d.x = d.x * aspect;
    let cs = cos(ang);
    let sn = sin(ang);
    var r = vec2<f32>(d.x * cs - d.y * sn, d.x * sn + d.y * cs) / max(scale, 1e-3);
    r.x = r.x / max(aspect, 1e-6);
    return r + vec2<f32>(0.5);
}

fn rnd(x: f32) -> f32 {
    return fract(sin(x * 12.9898) * 43758.5453);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let kind = i32(T.params.x + 0.5);
    let p = clamp(T.params.y, 0.0, 1.0);
    let uv = in.uv;
    let aspect = T.params.z / max(T.params.w, 1.0);
    let edge = 0.02;

    switch kind {
        // Çapraz geçiş
        case 0: { return mix(sa(uv), sb(uv), p); }
        // Siyaha / beyaza geçiş
        case 1, 2: {
            let mid = select(vec4<f32>(0.0, 0.0, 0.0, 1.0), vec4<f32>(1.0), kind == 2);
            if (p < 0.5) {
                return mix(sa(uv), mid, ease(p * 2.0));
            }
            return mix(mid, sb(uv), ease((p - 0.5) * 2.0));
        }
        // Silme: sola, sağa, yukarı, aşağı (kenar yumuşak)
        case 3, 4, 5, 6: {
            let pos = p * (1.0 + 2.0 * edge) - edge;
            var t = 0.0;
            if (kind == 3) { t = smoothstep(1.0 - pos - edge, 1.0 - pos + edge, uv.x); }
            if (kind == 4) { t = 1.0 - smoothstep(pos - edge, pos + edge, uv.x); }
            if (kind == 5) { t = smoothstep(1.0 - pos - edge, 1.0 - pos + edge, uv.y); }
            if (kind == 6) { t = 1.0 - smoothstep(pos - edge, pos + edge, uv.y); }
            return mix(sa(uv), sb(uv), t);
        }
        // Kaydır (B, A'nın üzerine kayarak gelir)
        case 7: { let e = ease(p); return over(sb(uv + vec2<f32>(1.0 - e, 0.0)), sa(uv)); }
        case 8: { let e = ease(p); return over(sb(uv - vec2<f32>(1.0 - e, 0.0)), sa(uv)); }
        // İt (ikisi birlikte hareket eder)
        case 9: { let e = ease(p); return over(sb(uv + vec2<f32>(1.0 - e, 0.0)), sa(uv + vec2<f32>(-e, 0.0))); }
        case 10: { let e = ease(p); return over(sb(uv - vec2<f32>(1.0 - e, 0.0)), sa(uv - vec2<f32>(-e, 0.0))); }
        // Yakınlaşma: A büyüyerek kaybolur
        case 11: {
            let e = ease(p);
            let s = 1.0 + e * 0.6;
            let auv = (uv - vec2<f32>(0.5)) / s + vec2<f32>(0.5);
            return mix(sa(auv), sb(uv), e);
        }
        // Daire açılış
        case 12: {
            var d = uv - vec2<f32>(0.5);
            d.x = d.x * aspect;
            let maxr = length(vec2<f32>(0.5 * aspect, 0.5));
            let r = ease(p) * maxr;
            let m = smoothstep(r - 0.01, r + 0.01, length(d));
            return mix(sb(uv), sa(uv), m);
        }
        // Bulanık geçiş
        case 13: {
            let amount = sin(p * 3.14159265);
            return mix(blurred(uv, amount, false), blurred(uv, amount, true), ease(p));
        }
        // Girdap
        case 14: {
            let strength = sin(p * 3.14159265) * 6.0;
            var d = uv - vec2<f32>(0.5);
            d.x = d.x * aspect;
            let r = length(d);
            let ang = strength * max(0.0, 0.7 - r);
            let u2 = rot_uv(uv, ang, 1.0, aspect);
            return mix(sa(u2), sb(u2), ease(p));
        }
        // Döndürerek: A dönüp küçülür, B dönerek büyür
        case 15: {
            let e = ease(p);
            let ua = rot_uv(uv, -e * 3.14159265, 1.0 - 0.6 * e, aspect);
            let ub = rot_uv(uv, (1.0 - e) * 3.14159265, 0.4 + 0.6 * e, aspect);
            return mix(sa(ua), sb(ub), smoothstep(0.3, 0.7, p));
        }
        // Sayfa kaydırma: A sola çekilir, kenarında gölge
        case 16: {
            let e = ease(p);
            let edge = 1.0 - e;
            let pa = sa(uv + vec2<f32>(e, 0.0));
            let dx = uv.x - edge;
            let sh = select(0.0, (1.0 - smoothstep(0.0, 0.06, dx)) * 0.5, dx >= 0.0);
            var pb = sb(uv);
            pb = vec4<f32>(pb.rgb * (1.0 - sh), pb.a);
            return over(pa, pb);
        }
        // Işık patlaması
        case 17: {
            let flash = pow(sin(p * 3.14159265), 2.0);
            var d = uv - vec2<f32>(0.5);
            d.x = d.x * aspect;
            let r = length(d);
            let rays = 0.5 + 0.5 * sin(atan2(d.y, d.x) * 12.0);
            let glow = flash * exp(-r * 3.0) * (0.6 + 0.4 * rays) * 2.0;
            let base = mix(sa(uv), sb(uv), smoothstep(0.4, 0.6, p));
            return vec4<f32>(min(base.rgb + vec3<f32>(glow), vec3<f32>(1.0)), max(base.a, min(glow, 1.0)));
        }
        // Glitch geçişi
        case 18: {
            let k = sin(p * 3.14159265);
            let row = floor(uv.y * 24.0);
            let h = rnd(row + floor(p * 20.0) * 7.31);
            var o = 0.0;
            if (h > 1.0 - k * 0.7) { o = (h - 0.5) * 0.3 * k; }
            let u2 = uv + vec2<f32>(o, 0.0);
            let split = vec2<f32>(0.01 * k, 0.0);
            if (p < 0.5) {
                let g = sa(u2);
                return vec4<f32>(sa(u2 + split).r, g.g, sa(u2 - split).b, g.a);
            }
            let g = sb(u2);
            return vec4<f32>(sb(u2 + split).r, g.g, sb(u2 - split).b, g.a);
        }
        // Kayan bulanık: itme + hareket bulanıklığı
        case 19: {
            let e = ease(p);
            let blur = sin(p * 3.14159265) * 0.08;
            var acc = vec4<f32>(0.0);
            for (var i = 0; i < 9; i = i + 1) {
                let k = (f32(i) / 8.0 - 0.5) * blur;
                acc = acc + over(sb(uv + vec2<f32>(1.0 - e + k, 0.0)), sa(uv + vec2<f32>(-e + k, 0.0)));
            }
            return acc / 9.0;
        }
        default: { return mix(sa(uv), sb(uv), p); }
    }
}
