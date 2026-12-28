#version 300 es
precision highp float;
uniform vec2 size;
uniform float time, seed, fuel;
uniform float edge[121];
out vec4 color;

float hash(vec2 p) { p = fract(p * vec2(234.34, 435.345)); p += dot(p, p + 34.23); return fract(p.x * p.y); }
vec2 way(vec2 i) { float a = 6.2831853 * hash(i); return vec2(cos(a), sin(a)); }
// Gradient noise, from 0 to 1. Simpler noise shows its grid in a flame.
float noise(vec2 p) {
  vec2 i = floor(p), f = p - i, u = f * f * f * (f * (f * 6. - 15.) + 10.);
  float a = dot(way(i), f), b = dot(way(i + vec2(1, 0)), f - vec2(1, 0));
  float c = dot(way(i + vec2(0, 1)), f - vec2(0, 1)), d = dot(way(i + 1.), f - 1.);
  return .5 + .72 * mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
const mat2 TURN = mat2(1.62, 1.22, -1.22, 1.62);
float fbm3(vec2 p) { float s = noise(p) * .57; p = TURN * p + 7.1; s += noise(p) * .286; p = TURN * p + 3.7; return s + noise(p) * .143; }
float fbm5(vec2 p) { float s = 0., a = .516; for (int i = 0; i < 5; i++) { s += a * noise(p); p = TURN * p + vec2(17.1, 9.2); a *= .5; } return s; }
float front(float x) { float f = clamp(x, 0., 1.) * 120.; int i = min(int(f), 119); return mix(edge[i], edge[i + 1], f - float(i)); }

void main() {
  vec2 uv = gl_FragCoord.xy / size;
  float px = 1. / size.y;
  // Narrow windows get flames of the same width, not fewer and fatter ones.
  float x = uv.x * max(size.x / size.y, .75);
  float d = uv.y - front(uv.x);
  if (d < -.34 || fuel < .001) { color = vec4(0.); return; }
  float a = 0.;
  vec3 rgb = vec3(0.);
  float flick = .55 + .9 * noise(vec2(x * 30. + seed, time * 6.));

  if (d < .74) {
    // Rising air bends everything above the edge, more so the higher it is.
    float up = max(d, 0.);
    vec2 q = vec2(x * 4.2, uv.y * 2.3 - time * 1.7);
    vec2 w = vec2(fbm3(q + seed), fbm3(q * 1.3 + vec2(5.2, 1.3) - time * .3)) - .5;
    float sway = w.x * (.20 + up * 1.5);

    // Some places burn high, others low, and it changes.
    float lick = smoothstep(.30, .70, noise(vec2(x * 4.3 + seed * 1.7 + sway * .8, time * .9)));
    float tall = fuel * (.15 + .33 * lick + .10 * noise(vec2(x * 11. + seed, time * 2.3)));
    float k = d / max(tall, .001);
    // Two sheets of flame at different speeds, stretched upwards.
    float n1 = fbm5(vec2(x * 8.2 + sway * 7., uv.y * 2.7 - time * 2.6) + w * 1.9);
    float n2 = fbm3(vec2(x * 19. - sway * 9., uv.y * 4.4 - time * 4.4) + w.yx * 1.6 + 31.);
    float n = clamp((n1 * .72 + n2 * .28 - .33) / .34, 0., 1.);
    // Full at the edge, torn into tongues towards the tips.
    float heat = .20 + .94 * n - k * (.78 + .16 * n) + .20 * exp(-k * 6.);
    float f = smoothstep(.0, 1.12, heat) * smoothstep(-2. * px, 6. * px, d);

    vec3 c = mix(vec3(.008, .020, .20), vec3(.015, .105, .88), smoothstep(.02, .32, f));
    c = mix(c, vec3(.035, .34, 1.), smoothstep(.28, .56, f));
    c = mix(c, vec3(.25, .72, 1.), smoothstep(.54, .80, f));
    c = mix(c, vec3(.88, .98, 1.), smoothstep(.80, 1., f));
    // Real blue flames are clear and violet where the gas leaves the fuel.
    float root = smoothstep(.26, .0, k) * smoothstep(0., 3. * px, d);
    c = mix(c, vec3(.17, .17, .96), root * .34);

    // Thin smoke above the tips.
    float smoke = smoothstep(.46, .74, fbm3(vec2(x * 3.6 + sway * 2., uv.y * 2.4 - time * .9) + w)) * smoothstep(.6, 1.5, k) * smoothstep(.62, .2, d) * .20 * fuel;
    rgb = vec3(.05, .07, .13) * smoke; a = smoke;
    // What is about to burn turns black and crumbles, with embers in it.
    float grain = fbm3(vec2(x * 24., uv.y * 24.) + seed);
    float scorch = smoothstep(.060, .002, d + (grain - .5) * .13) * smoothstep(-1. * px, 2. * px, d);
    rgb = rgb * (1. - scorch * .94) + vec3(.008, .012, .035) * scorch * .94; a += (1. - a) * scorch * .94;
    float ember = smoothstep(.66, .80, noise(vec2(x * 90., uv.y * 90.) + seed)) * scorch;
    // The flames themselves hide what is behind them only where they are dense.
    float body = smoothstep(.01, .46, f) * .97;
    rgb = rgb * (1. - body) + c * body * (.98 + .34 * f); a += (1. - a) * body;
    rgb += vec3(.30, .66, 1.) * ember * flick * (1. - body);
  }

  // From here on only light is added: the burning edge, its glow on both pages, and sparks.
  float line = exp(-abs(d) / (2.2 * px)) * flick + exp(-abs(d) / (8. * px)) * .30 * flick;
  rgb += vec3(.55, .86, 1.) * line * fuel;
  rgb += vec3(.035, .16, .92) * exp(-abs(d) * (d < 0. ? 9. : 3.4)) * .30 * fuel * (.88 + .12 * sin(time * 11. + seed));

  float s = 0.;
  for (int i = 0; i < 3; i++) {
    float l = float(i), cell = 15. + l * 10.;
    vec2 g = vec2(x * cell + sin(uv.y * 6. + time * 1.3 + l * 2.1) * .9, uv.y * cell * .6 - time * (4.4 + l * 2.6));
    vec2 id = floor(g), r = fract(g) - .5;
    float h = hash(id + seed + l * 31.7);
    vec2 o = (vec2(hash(id + 3.1), hash(id + 7.7)) - .5) * .55;
    s += step(.84, h) * smoothstep(.085 - l * .012, .0, length((r - o) * vec2(1., .62))) * (.45 + .55 * sin(time * 19. + h * 90.));
  }
  rgb += vec3(.55, .84, 1.) * max(s, 0.) * smoothstep(0., .05, d) * smoothstep(.8, .1, d) * fuel * 1.3;

  rgb += (hash(gl_FragCoord.xy + time) - .5) / 220. * step(.004, a);
  color = vec4(max(rgb, 0.), clamp(a, 0., 1.));
}
