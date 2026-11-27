// Klip efektleri: kaynak çözünürlüğünde tam ekran geçiş. Giriş/çıkış düz (straight) alfa.

struct Effect {
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
    p4: vec4<f32>,
    p5: vec4<f32>,
    info: vec4<f32>, // efekt kimliği, texel_w, texel_h, zaman tohumu
};

@group(0) @binding(0) var<uniform> E: Effect;
@group(1) @binding(0) var src_tex: texture_2d<f32>;
@group(1) @binding(1) var lut_tex: texture_3d<f32>;
@group(1) @binding(2) var samp: sampler;
@group(1) @binding(3) var plate_tex: texture_2d<f32>;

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

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn hash(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

// --- Renk yönetimi ---
fn srgb_to_lin(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn lin_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn pq_decode(e: vec3<f32>) -> vec3<f32> {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let p = pow(clamp(e, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / m2));
    return pow(max(p - vec3<f32>(c1), vec3<f32>(0.0)) / (vec3<f32>(c2) - c3 * p), vec3<f32>(1.0 / m1)) * 10000.0;
}

fn pq_encode(nits: vec3<f32>) -> vec3<f32> {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let y = pow(clamp(nits / 10000.0, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(m1));
    return pow((vec3<f32>(c1) + c2 * y) / (vec3<f32>(1.0) + c3 * y), vec3<f32>(m2));
}

fn hlg_inv_oetf(v: vec3<f32>) -> vec3<f32> {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.55991073;
    let lo = v * v / 3.0;
    let hi = (exp((v - vec3<f32>(c)) / a) + vec3<f32>(b)) / 12.0;
    return select(hi, lo, v <= vec3<f32>(0.5));
}

fn hlg_oetf(e: vec3<f32>) -> vec3<f32> {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.55991073;
    let x = max(e, vec3<f32>(0.0));
    let lo = sqrt(3.0 * x);
    let hi = a * log(max(12.0 * x - vec3<f32>(b), vec3<f32>(1e-6))) + vec3<f32>(c);
    return select(hi, lo, x <= vec3<f32>(1.0 / 12.0));
}

fn slog3_to_lin(x: vec3<f32>) -> vec3<f32> {
    let hi = pow(vec3<f32>(10.0), (x * 1023.0 - vec3<f32>(420.0)) / 261.5) * 0.19 - vec3<f32>(0.01);
    let lo = (x * 1023.0 - vec3<f32>(95.0)) * 0.01125 / (171.2102946929 - 95.0);
    return select(lo, hi, x >= vec3<f32>(171.2102946929 / 1023.0));
}

fn logc3_to_lin(x: vec3<f32>) -> vec3<f32> {
    let cut = 0.010591;
    let a = 5.555556;
    let b = 0.052272;
    let c = 0.247190;
    let d = 0.385537;
    let e = 5.367655;
    let f = 0.092809;
    let hi = (pow(vec3<f32>(10.0), (x - vec3<f32>(d)) / c) - vec3<f32>(b)) / a;
    let lo = (x - vec3<f32>(f)) / e;
    return select(lo, hi, x > vec3<f32>(e * cut + f));
}

fn vlog_to_lin(x: vec3<f32>) -> vec3<f32> {
    let hi = pow(vec3<f32>(10.0), (x - vec3<f32>(0.598206)) / 0.241514) - vec3<f32>(0.00873);
    let lo = (x - vec3<f32>(0.125)) / 5.6;
    return select(hi, lo, x < vec3<f32>(0.181));
}

fn decode_transfer(t: i32, c: vec3<f32>) -> vec3<f32> {
    switch t {
        case 0: { return srgb_to_lin(c); }
        case 1: { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.4)); }
        case 2: { return pq_decode(c) / 203.0; }
        case 3: { return pow(hlg_inv_oetf(c), vec3<f32>(1.2)) * (1000.0 / 203.0); }
        case 4: { return slog3_to_lin(c); }
        case 5: { return logc3_to_lin(c); }
        case 6: { return vlog_to_lin(c); }
        default: { return c; }
    }
}

// SDR'ye yumuşak vurgu sıkıştırması (0.8 üstü 1'e yaklaşır).
fn soft_clip(x: vec3<f32>) -> vec3<f32> {
    let k = 0.8;
    let over = max(x - vec3<f32>(k), vec3<f32>(0.0));
    let comp = vec3<f32>(k) + (1.0 - k) * (vec3<f32>(1.0) - exp(-over / (1.0 - k)));
    return select(x, comp, x > vec3<f32>(k));
}

fn param(i: i32) -> f32 {
    var arr = array<vec4<f32>, 6>(E.p0, E.p1, E.p2, E.p3, E.p4, E.p5);
    return arr[i >> 2u][i & 3];
}

// 5 noktalı (x = 0, .25, .5, .75, 1) Catmull-Rom eğrisi; `base` parametre ofseti.
fn curve(x: f32, base: i32) -> f32 {
    let xc = clamp(x, 0.0, 1.0);
    let f = xc * 4.0;
    let seg = min(i32(floor(f)), 3);
    let t = f - f32(seg);
    let y1 = param(base + seg);
    let y2 = param(base + seg + 1);
    var y0 = 2.0 * y1 - y2;
    if (seg > 0) { y0 = param(base + seg - 1); }
    var y3 = 2.0 * y2 - y1;
    if (seg < 3) { y3 = param(base + seg + 2); }
    let t2 = t * t;
    let t3 = t2 * t;
    var y = 0.5 * ((2.0 * y1) + (-y0 + y2) * t + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3);
    // Aralık dışı: uç eğimiyle doğrusal devam
    if (x > 1.0) { y = param(base + 4) + (x - 1.0) * (param(base + 4) - param(base + 3)) * 4.0; }
    if (x < 0.0) { y = param(base) + x * (param(base + 1) - param(base)) * 4.0; }
    return y;
}

fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let d = mx - mn;
    var h = 0.0;
    if (d > 1e-6) {
        if (mx == c.r) {
            h = (c.g - c.b) / d;
            if (h < 0.0) { h = h + 6.0; }
        } else if (mx == c.g) {
            h = (c.b - c.r) / d + 2.0;
        } else {
            h = (c.r - c.g) / d + 4.0;
        }
    }
    let s = select(0.0, d / mx, mx > 1e-6);
    return vec3<f32>(h * 60.0, s, mx);
}

fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    let h = fract(hsv.x / 360.0) * 6.0;
    let s = hsv.y;
    let v = hsv.z;
    let k = vec3<f32>(5.0, 3.0, 1.0);
    let t = (k + vec3<f32>(h)) % vec3<f32>(6.0);
    return v - v * s * max(min(min(t, vec3<f32>(4.0) - t), vec3<f32>(1.0)), vec3<f32>(0.0));
}

fn sample(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src_tex, samp, uv, 0.0);
}

fn color_adjust(c_in: vec3<f32>) -> vec3<f32> {
    var c = c_in;
    let exposure = E.p0.x;
    let brightness = E.p0.y;
    let contrast = E.p0.z;
    let saturation = E.p0.w;
    let vibrance = E.p1.x;
    let temperature = E.p1.y;
    let tint = E.p1.z;
    let highlights = E.p1.w;
    let shadows = E.p2.x;
    let gamma = max(E.p2.y, 0.01);

    c = c * exp2(exposure);
    c = c + vec3<f32>(brightness * 0.5);
    // Sıcaklık (mavi ↔ turuncu) ve ton (yeşil ↔ macenta)
    c = c * vec3<f32>(1.0 + temperature * 0.25, 1.0 - tint * 0.15, 1.0 - temperature * 0.25);
    c.r = c.r + tint * 0.05;
    c.b = c.b + tint * 0.05;
    let l = luma(c);
    // Açık / koyu tonlar
    let hl_w = smoothstep(0.5, 1.0, l);
    let sh_w = 1.0 - smoothstep(0.0, 0.5, l);
    c = c + vec3<f32>(highlights * 0.35 * hl_w) + vec3<f32>(shadows * 0.35 * sh_w);
    // Kontrast (orta gri çevresinde)
    c = (c - vec3<f32>(0.5)) * (1.0 + contrast) + vec3<f32>(0.5);
    // Doygunluk ve canlılık
    let l2 = luma(c);
    c = mix(vec3<f32>(l2), c, 1.0 + saturation);
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let sat = mx - mn;
    c = mix(vec3<f32>(luma(c)), c, 1.0 + vibrance * (1.0 - sat));
    c = pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / gamma));
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn blur(uv: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    let radius = E.p0.x;
    if (radius < 0.5) {
        return sample(uv);
    }
    let sigma = max(radius * 0.5, 0.5);
    let steps = i32(min(ceil(radius), 48.0));
    let stride = max(radius / f32(steps), 1.0);
    var acc = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var i = -steps; i <= steps; i = i + 1) {
        let o = f32(i) * stride;
        let w = exp(-(o * o) / (2.0 * sigma * sigma));
        let s = sample(uv + dir * o);
        // Alfa ağırlıklı (kenarlarda renk sızmasını önler)
        acc = acc + vec4<f32>(s.rgb * s.a, s.a) * w;
        wsum = wsum + w;
    }
    acc = acc / wsum;
    let rgb = select(vec3<f32>(0.0), acc.rgb / acc.a, acc.a > 1e-5);
    return vec4<f32>(rgb, acc.a);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let id = i32(E.info.x + 0.5);
    let texel = E.info.yz;
    let uv = in.uv;
    let src = sample(uv);
    var c = src.rgb;
    var a = src.a;

    switch id {
        // Renk ayarı
        case 0: { c = color_adjust(c); }
        // LUT
        case 1: {
            let n = f32(textureDimensions(lut_tex).x);
            let coord = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * ((n - 1.0) / n) + vec3<f32>(0.5 / n);
            let lut = textureSampleLevel(lut_tex, samp, coord, 0.0).rgb;
            c = mix(c, lut, E.p0.x);
        }
        // Siyah-beyaz
        case 2: { c = mix(c, vec3<f32>(luma(c)), E.p0.x); }
        // Sepya
        case 3: {
            let s = vec3<f32>(
                dot(c, vec3<f32>(0.393, 0.769, 0.189)),
                dot(c, vec3<f32>(0.349, 0.686, 0.168)),
                dot(c, vec3<f32>(0.272, 0.534, 0.131)),
            );
            c = mix(c, min(s, vec3<f32>(1.0)), E.p0.x);
        }
        // Ters çevir
        case 4: { c = mix(c, vec3<f32>(1.0) - c, E.p0.x); }
        // Bulanıklık yatay / dikey
        case 5: { return blur(uv, vec2<f32>(texel.x, 0.0)); }
        case 6: { return blur(uv, vec2<f32>(0.0, texel.y)); }
        // Keskinleştir
        case 7: {
            let n = sample(uv + vec2<f32>(0.0, -texel.y)).rgb
                + sample(uv + vec2<f32>(0.0, texel.y)).rgb
                + sample(uv + vec2<f32>(-texel.x, 0.0)).rgb
                + sample(uv + vec2<f32>(texel.x, 0.0)).rgb;
            c = clamp(c * (1.0 + 4.0 * E.p0.x) - n * E.p0.x, vec3<f32>(0.0), vec3<f32>(1.0));
        }
        // Vinyet
        case 8: {
            let aspect = texel.y / max(texel.x, 1e-6);
            var d = uv - vec2<f32>(0.5);
            d.x = d.x * (1.0 / max(aspect, 1e-6));
            let dist = length(d) * 1.4142;
            let v = smoothstep(E.p0.y, E.p0.y - E.p0.z, dist);
            c = c * mix(1.0, v, E.p0.x);
        }
        // Gren
        case 9: {
            let cell = floor(in.pos.xy / max(E.p0.y, 0.5));
            let n = hash(cell + vec2<f32>(E.info.w * 13.0, E.info.w * 7.0)) - 0.5;
            c = clamp(c + vec3<f32>(n * E.p0.x), vec3<f32>(0.0), vec3<f32>(1.0));
        }
        // Chroma key
        case 10: {
            let key = vec3<f32>(E.p0.x, E.p0.y, E.p0.z);
            let similarity = E.p0.w;
            let smoothness = max(E.p1.x, 0.001);
            let spill = E.p1.y;
            // YCbCr uzayında renk mesafesi
            let to_cbcr = mat3x3<f32>(
                vec3<f32>(0.299, -0.169, 0.5),
                vec3<f32>(0.587, -0.331, -0.419),
                vec3<f32>(0.114, 0.5, -0.081),
            );
            let ck = (to_cbcr * key).yz;
            let cc = (to_cbcr * c).yz;
            let dist = distance(ck, cc);
            let mask = smoothstep(similarity * 0.5, similarity * 0.5 + smoothness * 0.5, dist);
            a = a * mask;
            // Taşma bastırma: anahtar rengin baskın kanalını azalt
            let l = luma(c);
            let spill_amt = clamp((1.0 - mask) * 2.0 + 0.2, 0.0, 1.0) * spill;
            if (key.g >= key.r && key.g >= key.b) {
                c.g = mix(c.g, min(c.g, (c.r + c.b) * 0.5), spill_amt);
            } else if (key.b >= key.r) {
                c.b = mix(c.b, min(c.b, (c.r + c.g) * 0.5), spill_amt);
            }
            c = mix(c, vec3<f32>(l), 0.0);
        }
        // Mozaik
        case 11: {
            let block = max(E.p0.x, 1.0);
            let dims = 1.0 / max(texel, vec2<f32>(1e-6));
            let cell = (floor(uv * dims / block) + vec2<f32>(0.5)) * block / dims;
            let s = sample(cell);
            c = s.rgb;
            a = s.a;
        }
        // Fark anahtarı: temiz plakaya yakın pikseller saydam olur
        case 19: {
            let plate = textureSampleLevel(plate_tex, samp, uv, 0.0).rgb;
            let d = distance(c, plate) / 1.7320508;
            let m = smoothstep(E.p0.x, E.p0.x + max(E.p0.y, 0.001), d);
            if (E.p0.z > 0.5) {
                c = vec3<f32>(m);
            } else {
                a = a * m;
            }
        }
        // Ön-çarpımı geri al (alt kompozisyon → düz alfa)
        case 12: {
            if (a > 1e-5) { c = c / a; }
        }
        // Transfer + gamut: kaynak renk uzayı → doğrusal Rec.709 → (ekran kodu)
        case 13: {
            var lin = decode_transfer(i32(E.p0.x + 0.5), c);
            lin = vec3<f32>(dot(E.p1.xyz, lin), dot(E.p2.xyz, lin), dot(E.p3.xyz, lin)) * E.p0.z;
            if (E.p0.w > 0.5) { lin = soft_clip(max(lin, vec3<f32>(0.0))); }
            if (i32(E.p0.y + 0.5) == 0) { c = lin_to_srgb(lin); } else { c = lin; }
        }
        // Çıktı dönüşümü: çalışma uzayı → SDR / PQ / HLG
        case 15: {
            var rgb = c;
            if (a > 1e-5) { rgb = rgb / a; }
            var lin = rgb;
            if (E.p0.y < 0.5) { lin = srgb_to_lin(rgb); }
            let mode = i32(E.p0.x + 0.5);
            if (mode == 0) {
                c = lin_to_srgb(soft_clip(max(lin, vec3<f32>(0.0))));
            } else {
                // Rec.709 → Rec.2020 (doğrusal)
                let l2020 = max(vec3<f32>(
                    dot(vec3<f32>(0.6274, 0.3293, 0.0433), lin),
                    dot(vec3<f32>(0.0691, 0.9195, 0.0114), lin),
                    dot(vec3<f32>(0.0164, 0.0880, 0.8956), lin),
                ), vec3<f32>(0.0));
                let nits = l2020 * E.p0.z;
                if (mode == 1) {
                    c = pq_encode(nits);
                } else {
                    // HLG: 1000 nit ekran, sistem gaması 1.2 ters OOTF (kanal başına)
                    c = hlg_oetf(pow(nits / 1000.0, vec3<f32>(1.0 / 1.2)));
                }
            }
            a = 1.0;
        }
        // Renk tekerlekleri: lift / gamma / gain
        case 16: {
            let lift = E.p0.xyz + vec3<f32>(E.p0.w);
            let gam = E.p1.xyz + vec3<f32>(E.p1.w);
            let gain = E.p2.xyz + vec3<f32>(E.p2.w);
            var x = c * (vec3<f32>(1.0) + gain) + lift * 0.5 * (vec3<f32>(1.0) - c);
            c = pow(max(x, vec3<f32>(0.0)), exp2(-gam));
        }
        // Eğriler: ana (0..4), R (5..9), G (10..14), B (15..19)
        case 17: {
            c = vec3<f32>(curve(c.r, 0), curve(c.g, 0), curve(c.b, 0));
            c = vec3<f32>(curve(c.r, 5), curve(c.g, 10), curve(c.b, 15));
        }
        // HSL ikincil
        case 18: {
            let hsv = rgb_to_hsv(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)));
            let soft = E.p1.y;
            let width = E.p0.y;
            let dist = abs(((hsv.x - E.p0.x + 540.0) % 360.0) - 180.0);
            let hue_m = 1.0 - smoothstep(width * 0.5, width * 0.5 + max(soft * width, 1.0), dist);
            let sat_m = smoothstep(E.p0.z - soft * 0.2, E.p0.z + soft * 0.2 + 0.001, hsv.y);
            let l = luma(c);
            let lum_m = smoothstep(E.p0.w - soft * 0.2, E.p0.w + soft * 0.2 + 0.001, l)
                * (1.0 - smoothstep(E.p1.x - soft * 0.2 - 0.001, E.p1.x + soft * 0.2, l));
            let m = hue_m * sat_m * lum_m;
            if (E.p2.y > 0.5) {
                c = vec3<f32>(m);
            } else {
                let h2 = hsv.x + E.p1.z * m;
                let s2 = clamp(hsv.y * (1.0 + E.p1.w * m), 0.0, 1.0);
                let v2 = max(hsv.z * (1.0 + E.p2.x * m), 0.0);
                c = hsv_to_rgb(vec3<f32>(h2, s2, v2));
            }
        }
        // Işık sızması: hareketli sıcak ışık lekeleri (ekran karışımı)
        case 20: {
            let t = E.info.w / (0.137 * 24.0) * E.p0.z;
            let sc = max(E.p0.w, 0.05);
            let q1 = vec2<f32>(0.2 + 0.25 * sin(t * 0.7), 0.3 + 0.2 * cos(t * 0.5));
            let q2 = vec2<f32>(0.85 + 0.1 * cos(t * 0.4), 0.75 + 0.2 * sin(t * 0.6));
            let d1 = length((uv - q1) / sc);
            let d2 = length((uv - q2) / sc);
            let c1 = hsv_to_rgb(vec3<f32>(E.p0.y, 0.8, 1.0));
            let c2 = hsv_to_rgb(vec3<f32>((E.p0.y + 40.0) % 360.0, 0.6, 1.0));
            let glow = c1 * exp(-d1 * d1 * 6.0) + c2 * exp(-d2 * d2 * 4.0) * 0.8;
            c = vec3<f32>(1.0) - (vec3<f32>(1.0) - c) * (vec3<f32>(1.0) - clamp(glow * E.p0.x, vec3<f32>(0.0), vec3<f32>(1.0)));
        }
        // Kromatik sapma
        case 21: {
            let ang = radians(E.p0.y);
            let off = vec2<f32>(cos(ang), sin(ang)) * E.p0.x * texel;
            let sr = sample(uv + off);
            let sbl = sample(uv - off);
            c = vec3<f32>(sr.r, c.g, sbl.b);
            a = max(a, max(sr.a, sbl.a));
        }
        // Glitch: şerit kaymaları + RGB ayrışması
        case 22: {
            let amt = E.p0.x;
            let rows = max(E.p0.y, 1.0);
            let tt = floor(E.info.w / 0.137 * E.p0.z / 24.0);
            let row = floor(uv.y * rows);
            let h = hash(vec2<f32>(row, tt));
            var o = 0.0;
            if (h > 1.0 - amt * 0.6) {
                o = (hash(vec2<f32>(row * 1.7, tt + 3.1)) - 0.5) * 0.15 * amt;
            }
            let u2 = uv + vec2<f32>(o, 0.0);
            let split = vec2<f32>(texel.x * 8.0 * amt, 0.0);
            let s0 = sample(u2);
            c = vec3<f32>(sample(u2 + split).r, s0.g, sample(u2 - split).b);
            a = s0.a;
        }
        // VHS: yatay titreme, renk taşması, tarama çizgileri, parazit
        case 23: {
            let amt = E.p0.x;
            let t = E.info.w;
            let wob = (hash(vec2<f32>(floor(uv.y * 240.0), floor(t * 7.3))) - 0.5) * 0.004 * amt;
            let u2 = uv + vec2<f32>(wob, 0.0);
            let s0 = sample(u2);
            let bleed = vec2<f32>(texel.x * 3.0 * amt, 0.0);
            var col = vec3<f32>(sample(u2 + bleed).r, s0.g, sample(u2 - bleed).b);
            col = mix(vec3<f32>(luma(col)), col, 1.0 - 0.3 * amt) * (1.0 - 0.08 * amt) + vec3<f32>(0.04 * amt);
            let scan = 1.0 - E.p0.z * 0.25 * (0.5 + 0.5 * sin(in.pos.y * 3.14159));
            let n = (hash(in.pos.xy + vec2<f32>(t * 91.0, t * 37.0)) - 0.5) * E.p0.y * 0.25;
            c = clamp(col * scan + vec3<f32>(n), vec3<f32>(0.0), vec3<f32>(1.0));
            a = s0.a;
        }
        // Yönlü bulanıklık
        case 24: {
            let ang = radians(E.p0.y);
            let dir = vec2<f32>(cos(ang), sin(ang)) * texel * E.p0.x;
            var acc = vec4<f32>(0.0);
            for (var i = 0; i < 24; i = i + 1) {
                let s = sample(uv + dir * (f32(i) / 23.0 - 0.5));
                acc = acc + vec4<f32>(s.rgb * s.a, s.a);
            }
            acc = acc / 24.0;
            return vec4<f32>(select(vec3<f32>(0.0), acc.rgb / acc.a, acc.a > 1e-5), acc.a);
        }
        // Dönen (radyal) bulanıklık
        case 25: {
            let center = vec2<f32>(E.p0.y, E.p0.z);
            let aspect = texel.y / max(texel.x, 1e-6);
            var d = uv - center;
            d.x = d.x * aspect;
            var acc = vec4<f32>(0.0);
            for (var i = 0; i < 24; i = i + 1) {
                let ang = radians(E.p0.x) * (f32(i) / 23.0 - 0.5);
                let cs = cos(ang);
                let sn = sin(ang);
                var r = vec2<f32>(d.x * cs - d.y * sn, d.x * sn + d.y * cs);
                r.x = r.x / max(aspect, 1e-6);
                let s = sample(center + r);
                acc = acc + vec4<f32>(s.rgb * s.a, s.a);
            }
            acc = acc / 24.0;
            return vec4<f32>(select(vec3<f32>(0.0), acc.rgb / acc.a, acc.a > 1e-5), acc.a);
        }
        // Yakınlaşma bulanıklığı
        case 26: {
            let center = vec2<f32>(E.p0.y, E.p0.z);
            var acc = vec4<f32>(0.0);
            for (var i = 0; i < 24; i = i + 1) {
                let k = 1.0 - E.p0.x * 0.5 * (f32(i) / 23.0);
                let s = sample(center + (uv - center) * k);
                acc = acc + vec4<f32>(s.rgb * s.a, s.a);
            }
            acc = acc / 24.0;
            return vec4<f32>(select(vec3<f32>(0.0), acc.rgb / acc.a, acc.a > 1e-5), acc.a);
        }
        // Kenar algılama (Sobel)
        case 27: {
            let l00 = luma(sample(uv + texel * vec2<f32>(-1.0, -1.0)).rgb);
            let l10 = luma(sample(uv + texel * vec2<f32>(0.0, -1.0)).rgb);
            let l20 = luma(sample(uv + texel * vec2<f32>(1.0, -1.0)).rgb);
            let l01 = luma(sample(uv + texel * vec2<f32>(-1.0, 0.0)).rgb);
            let l21 = luma(sample(uv + texel * vec2<f32>(1.0, 0.0)).rgb);
            let l02 = luma(sample(uv + texel * vec2<f32>(-1.0, 1.0)).rgb);
            let l12 = luma(sample(uv + texel * vec2<f32>(0.0, 1.0)).rgb);
            let l22 = luma(sample(uv + texel * vec2<f32>(1.0, 1.0)).rgb);
            let gx = -l00 - 2.0 * l01 - l02 + l20 + 2.0 * l21 + l22;
            let gy = -l00 - 2.0 * l10 - l20 + l02 + 2.0 * l12 + l22;
            var e = vec3<f32>(clamp(length(vec2<f32>(gx, gy)) * 2.0, 0.0, 1.0));
            if (E.p0.y > 0.5) { e = vec3<f32>(1.0) - e; }
            c = mix(c, e, E.p0.x);
        }
        // Posterize
        case 28: {
            let n = max(floor(E.p0.x), 2.0) - 1.0;
            c = floor(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * n + vec3<f32>(0.5)) / n;
        }
        // İki ton
        case 29: {
            let l = luma(c);
            let tone = mix(E.p0.yzw, E.p1.xyz, clamp(l, 0.0, 1.0));
            c = mix(c, tone, E.p0.x);
        }
        // Tek rengi bırak
        case 30: {
            let hsv = rgb_to_hsv(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)));
            let dist = abs(((hsv.x - E.p0.x + 540.0) % 360.0) - 180.0);
            let w = E.p0.y * 0.5;
            let m = 1.0 - smoothstep(w, w + max(E.p0.z * 60.0, 1.0), dist);
            let keep = m * smoothstep(0.08, 0.2, hsv.y);
            c = mix(c, mix(vec3<f32>(luma(c)), c, keep), E.p0.w);
        }
        // Ayna
        case 31: {
            var u = uv;
            let m = i32(E.p0.x + 0.5);
            if (m == 0 && u.x > 0.5) { u.x = 1.0 - u.x; }
            if (m == 1 && u.x < 0.5) { u.x = 1.0 - u.x; }
            if (m == 2 && u.y > 0.5) { u.y = 1.0 - u.y; }
            if (m == 3 && u.y < 0.5) { u.y = 1.0 - u.y; }
            let s = sample(u);
            c = s.rgb;
            a = s.a;
        }
        // Döşeme
        case 32: {
            let n = max(floor(E.p0.x), 1.0);
            let cell = floor(uv * n);
            var u = fract(uv * n);
            if (E.p0.y > 0.5) {
                if (i32(cell.x) % 2 == 1) { u.x = 1.0 - u.x; }
                if (i32(cell.y) % 2 == 1) { u.y = 1.0 - u.y; }
            }
            let s = sample(u);
            c = s.rgb;
            a = s.a;
        }
        default: {}
    }
    return vec4<f32>(c, a);
}
