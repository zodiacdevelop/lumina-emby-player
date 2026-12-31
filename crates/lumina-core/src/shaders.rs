use std::fs;
use std::path::{Path, PathBuf};

/// Built-in lightweight mpv GLSL hook shader presets compatible with both
/// `vo=gpu-next` (libplacebo / D3D11 / MoltenVK) and `vo=libmpv` (OpenGL).
///
/// Materialized lazily into `<app_data_dir>/shaders/` so standalone portable
/// ZIPs and macOS `.app` bundles never rely on fragile external asset paths.
const SHADER_ANIME4K_FAST: &str = r#"//!DESC Lumina Anime4K Fast Line Enhance
//!HOOK MAIN
//!BIND HOOKED
//!WHEN OUTPUT.w HOOKED.w > OUTPUT.h HOOKED.h > +

float luma_of(vec3 c) {
    return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

vec4 hook() {
    vec4 center = HOOKED_texOff(0);
    vec3 n = HOOKED_texOff(vec2(0.0, -1.0)).rgb;
    vec3 s = HOOKED_texOff(vec2(0.0,  1.0)).rgb;
    vec3 w = HOOKED_texOff(vec2(-1.0, 0.0)).rgb;
    vec3 e = HOOKED_texOff(vec2( 1.0, 0.0)).rgb;

    float lc = luma_of(center.rgb);
    float lmin = min(lc, min(min(luma_of(n), luma_of(s)), min(luma_of(w), luma_of(e))));
    float lmax = max(lc, max(max(luma_of(n), luma_of(s)), max(luma_of(w), luma_of(e))));

    // Adaptive dark-line thinning & crisp edge contrast without ringing
    vec3 avg = 0.25 * (n + s + w + e);
    float contrast = clamp(lmax - lmin, 0.0, 1.0);
    float strength = mix(0.28, 0.55, smoothstep(0.05, 0.35, contrast));
    vec3 sharp = center.rgb + (center.rgb - avg) * strength;

    // Gentle dark-line darkening for anime outlines
    float dark_edge = smoothstep(0.08, 0.45, lmax - lc) * 0.14;
    sharp = mix(sharp, sharp * (1.0 - dark_edge), 0.7);

    vec3 cmin = min(center.rgb, min(min(n, s), min(w, e)));
    vec3 cmax = max(center.rgb, max(max(n, s), max(w, e)));
    return vec4(clamp(sharp, cmin * 0.94, cmax * 1.04), center.a);
}
"#;

const SHADER_ANIME4K_HQ: &str = r#"//!DESC Lumina Anime4K HQ Restore + Line Sharpen
//!HOOK LUMA
//!BIND HOOKED

vec4 hook() {
    float c  = HOOKED_texOff(0).x;
    float tl = HOOKED_texOff(vec2(-1.0, -1.0)).x;
    float t  = HOOKED_texOff(vec2( 0.0, -1.0)).x;
    float tr = HOOKED_texOff(vec2( 1.0, -1.0)).x;
    float l  = HOOKED_texOff(vec2(-1.0,  0.0)).x;
    float r  = HOOKED_texOff(vec2( 1.0,  0.0)).x;
    float bl = HOOKED_texOff(vec2(-1.0,  1.0)).x;
    float b  = HOOKED_texOff(vec2( 0.0,  1.0)).x;
    float br = HOOKED_texOff(vec2( 1.0,  1.0)).x;

    float gx = -tl - 2.0 * l - bl + tr + 2.0 * r + br;
    float gy = -tl - 2.0 * t - tr + bl + 2.0 * b + br;
    float grad = clamp(sqrt(gx * gx + gy * gy), 0.0, 1.0);

    float blur = (tl + 2.0 * t + tr + 2.0 * l + 4.0 * c + 2.0 * r + bl + 2.0 * b + br) / 16.0;
    float lmin = min(c, min(min(t, b), min(l, r)));
    float lmax = max(c, max(max(t, b), max(l, r)));

    // Edge-preserving mild denoise in flat anime regions + strong outline crispness
    float flat_mask = 1.0 - smoothstep(0.03, 0.14, grad);
    float denoised = mix(c, blur, flat_mask * 0.25);
    float detail = (c - blur) * mix(0.20, 0.85, smoothstep(0.08, 0.45, grad));
    float dark_outline = smoothstep(0.10, 0.42, lmax - c) * 0.18;
    float out_l = clamp(denoised + detail - dark_outline * c, lmin * 0.90, lmax * 1.05);
    return vec4(out_l, 0.0, 0.0, 1.0);
}

//!DESC Lumina Anime4K HQ Final CAS
//!HOOK MAIN
//!BIND HOOKED

vec4 hook() {
    vec4 center = HOOKED_texOff(0);
    vec3 a = HOOKED_texOff(vec2( 0.0, -1.0)).rgb;
    vec3 b = HOOKED_texOff(vec2(-1.0,  0.0)).rgb;
    vec3 c = center.rgb;
    vec3 d = HOOKED_texOff(vec2( 1.0,  0.0)).rgb;
    vec3 e = HOOKED_texOff(vec2( 0.0,  1.0)).rgb;

    vec3 mn = min(min(min(a, b), min(d, e)), c);
    vec3 mx = max(max(max(a, b), max(d, e)), c);
    vec3 amp = clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0);
    amp = sqrt(amp);
    vec3 w = amp * -0.14;
    vec3 out_rgb = clamp((c + (a + b + d + e) * w) / (1.0 + 4.0 * w), 0.0, 1.0);
    return vec4(out_rgb, center.a);
}
"#;

const SHADER_CINEMA_CAS: &str = r#"//!DESC Lumina Cinema Contrast Adaptive Sharpening (AMD CAS)
//!HOOK MAIN
//!BIND HOOKED

vec4 hook() {
    vec4 center = HOOKED_texOff(0);
    vec3 a = HOOKED_texOff(vec2(-1.0, -1.0)).rgb;
    vec3 b = HOOKED_texOff(vec2( 0.0, -1.0)).rgb;
    vec3 c = HOOKED_texOff(vec2( 1.0, -1.0)).rgb;
    vec3 d = HOOKED_texOff(vec2(-1.0,  0.0)).rgb;
    vec3 e = center.rgb;
    vec3 f = HOOKED_texOff(vec2( 1.0,  0.0)).rgb;
    vec3 g = HOOKED_texOff(vec2(-1.0,  1.0)).rgb;
    vec3 h = HOOKED_texOff(vec2( 0.0,  1.0)).rgb;
    vec3 i = HOOKED_texOff(vec2( 1.0,  1.0)).rgb;

    vec3 mn = min(min(min(d, e), min(f, b)), h);
    vec3 mn2 = min(mn, min(min(a, c), min(g, i)));
    mn += mn2;

    vec3 mx = max(max(max(d, e), max(f, b)), h);
    vec3 mx2 = max(mx, max(max(a, c), max(g, i)));
    mx += mx2;

    vec3 rcp_m = 1.0 / max(mx, vec3(1e-4));
    vec3 amp = clamp(min(mn, 2.0 - mx) * rcp_m, 0.0, 1.0);
    amp = sqrt(amp);

    // Peak sharpness ~0.65 balanced for 1080p -> 4K live-action movies without halo artifacts
    float peak = -1.0 / mix(8.0, 5.0, 0.65);
    vec3 w = amp * peak;
    vec3 rcp_w = 1.0 / (1.0 + 4.0 * w);
    vec3 out_rgb = clamp(((b + d + f + h) * w + e) * rcp_w, 0.0, 1.0);
    return vec4(out_rgb, center.a);
}
"#;

const SHADER_DEBAND_CLARITY: &str = r#"//!DESC Lumina Cinema Subtle Clarity
//!HOOK MAIN
//!BIND HOOKED

vec4 hook() {
    vec4 center = HOOKED_texOff(0);
    vec3 b = HOOKED_texOff(vec2( 0.0, -1.0)).rgb;
    vec3 d = HOOKED_texOff(vec2(-1.0,  0.0)).rgb;
    vec3 f = HOOKED_texOff(vec2( 1.0,  0.0)).rgb;
    vec3 h = HOOKED_texOff(vec2( 0.0,  1.0)).rgb;
    vec3 mn = min(min(min(b, d), min(f, h)), center.rgb);
    vec3 mx = max(max(max(b, d), max(f, h)), center.rgb);
    vec3 amp = sqrt(clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0));
    vec3 w = amp * -0.09;
    vec3 out_rgb = clamp((center.rgb + (b + d + f + h) * w) / (1.0 + 4.0 * w), 0.0, 1.0);
    return vec4(out_rgb, center.a);
}
"#;

pub struct ResolvedShaderPlan {
    pub glsl_paths: Vec<PathBuf>,
    pub enable_deband: bool,
}

fn ensure_shader_file(dir: &Path, filename: &str, content: &str) -> Option<PathBuf> {
    if fs::create_dir_all(dir).is_err() {
        return None;
    }
    let path = dir.join(filename);
    let needs_write = match fs::read_to_string(&path) {
        Ok(existing) => existing != content,
        Err(_) => true,
    };
    if needs_write && fs::write(&path, content).is_err() {
        return None;
    }
    Some(path)
}

/// Materializes built-in presets or validates user `.glsl` files and returns
/// the exact shader file list + native `deband` flag for `libmpv`.
pub fn resolve_shader_plan(
    app_data_dir: &Path,
    preset: &str,
    custom_paths: &[String],
) -> ResolvedShaderPlan {
    let shader_dir = app_data_dir.join("shaders");
    match preset.trim().to_ascii_lowercase().as_str() {
        "anime4k_fast" => ResolvedShaderPlan {
            glsl_paths: ensure_shader_file(
                &shader_dir,
                "lumina_anime4k_fast.glsl",
                SHADER_ANIME4K_FAST,
            )
            .into_iter()
            .collect(),
            enable_deband: false,
        },
        "anime4k_hq" => ResolvedShaderPlan {
            glsl_paths: ensure_shader_file(
                &shader_dir,
                "lumina_anime4k_hq.glsl",
                SHADER_ANIME4K_HQ,
            )
            .into_iter()
            .collect(),
            enable_deband: true,
        },
        "fsrcnnx_like" | "cinema_cas" => ResolvedShaderPlan {
            glsl_paths: ensure_shader_file(
                &shader_dir,
                "lumina_cinema_cas.glsl",
                SHADER_CINEMA_CAS,
            )
            .into_iter()
            .collect(),
            enable_deband: false,
        },
        "deband_cinema" => ResolvedShaderPlan {
            glsl_paths: ensure_shader_file(
                &shader_dir,
                "lumina_deband_clarity.glsl",
                SHADER_DEBAND_CLARITY,
            )
            .into_iter()
            .collect(),
            enable_deband: true,
        },
        "custom" => {
            let valid = custom_paths
                .iter()
                .map(|p| PathBuf::from(p.trim()))
                .filter(|p| {
                    p.exists()
                        && p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("glsl") || e.eq_ignore_ascii_case("hook"))
                })
                .collect();
            ResolvedShaderPlan {
                glsl_paths: valid,
                enable_deband: false,
            }
        }
        _ => ResolvedShaderPlan {
            glsl_paths: Vec::new(),
            enable_deband: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builtin_shaders_materialize_and_validate() {
        let tmp = std::env::temp_dir().join(format!("lumina_shader_test_{}", uuid::Uuid::new_v4()));
        for preset in ["anime4k_fast", "anime4k_hq", "fsrcnnx_like", "deband_cinema"] {
            let plan = resolve_shader_plan(&tmp, preset, &[]);
            assert_eq!(plan.glsl_paths.len(), 1, "preset {preset} should yield 1 shader");
            let txt = fs::read_to_string(&plan.glsl_paths[0]).expect("shader file readable");
            assert!(txt.contains("//!HOOK"), "preset {preset} missing //!HOOK");
            assert!(txt.contains("//!BIND HOOKED"), "preset {preset} missing //!BIND HOOKED");
            assert!(txt.contains("vec4 hook()"), "preset {preset} missing vec4 hook()");
        }
        let off = resolve_shader_plan(&tmp, "off", &[]);
        assert!(off.glsl_paths.is_empty());
        assert!(!off.enable_deband);
        let _ = fs::remove_dir_all(&tmp);
    }
}
