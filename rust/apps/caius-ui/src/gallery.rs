//! Artifacts to start from. Each one is complete and works, so the library shows what an
//! artifact is before anyone has made one.

pub struct Item {
    pub name: &'static str,
    pub kind: &'static str,
    /// The words under its name.
    pub what: &'static str,
    /// What to ask for to get something like it.
    pub ask: &'static str,
    pub body: &'static str,
}

pub const ALL: [Item; 6] = [
    Item {
        name: "Launch plan",
        kind: "doc",
        what: "Docs",
        ask: "Turn these notes into a clear plan with owners, dates and open questions:\n\n",
        body: PLAN,
    },
    Item {
        name: "Q3 review",
        kind: "slides",
        what: "Slides",
        ask: "Make a short slide deck that reviews our quarter: results, what worked, what did not, next steps. The numbers are:\n\n",
        body: REVIEW,
    },
    Item {
        name: "Night sky",
        kind: "html",
        what: "App",
        ask: "Build an interactive night sky where I can draw my own constellations",
        body: SKY,
    },
    Item {
        name: "Checkout",
        kind: "html",
        what: "Design",
        ask: "Design a calm, trustworthy checkout page for a small shop that sells ",
        body: CHECKOUT,
    },
    Item {
        name: "Habits",
        kind: "html",
        what: "App",
        ask: "Build a habit tracker that keeps my streaks and works well on a phone",
        body: HABITS,
    },
    Item {
        name: "Focus timer",
        kind: "html",
        what: "App",
        ask: "Build a focus timer with sessions, breaks and a count of finished rounds",
        body: TIMER,
    },
];

/// Ideas for \u{201c}Surprise me\u{201d}.
pub const SURPRISE: [&str; 8] = [
    "Build a tiny synthesizer I can play with my keyboard or by touch",
    "Make a color palette explorer that names each color like a poet would",
    "Build a calm breathing exercise with a shape that grows and shrinks",
    "Design a boarding pass for a trip to the moon",
    "Make a game where I steer a paper boat between raindrops",
    "Write a one-page field guide to the clouds, with a drawing of each one",
    "Build a generator for patterns in the style of old bus seats",
    "Make a slide deck that explains time zones to a cat",
];

/// (icon, title, kind, message)
pub const START: [(&str, &str, &str, &str); 4] = [
    ("cards", "Build a habit tracker", "App", "Build a habit tracker that keeps my streaks and works well on a phone"),
    (
        "note",
        "Turn notes into a plan",
        "Docs",
        "Turn these notes into a clear plan with owners, dates and open questions:\n\n",
    ),
    ("palette", "Mock up a landing page", "Design", "Design a landing page for "),
    ("easel", "Pitch an idea", "Slides", "Make a slide deck with 6 slides that pitches this idea: "),
];

const PLAN: &str = "# Launch plan

**Goal:** open the first version to 50 people by the end of the month, and learn from them.

## What has to be true

- [x] Sign-up works on a phone
- [x] Support address is answered within a day
- [ ] Prices are decided
- [ ] Legal pages are reviewed

## Timeline

| Week | Work | Who |
|---|---|---|
| 1 | Finish the invite page | Mara |
| 2 | Test with five friends | Everyone |
| 3 | Fix what they found | Jon |
| 4 | Invite the first 50 | Mara |

## Risks

> If the invite page is late, we start with ten people instead of moving the date.

## Open questions

1. Who writes the first newsletter?
2. Do early users keep a lower price?
";

const REVIEW: &str = r##"<section><p>Third quarter</p><h1>Repeat buyers drove growth</h1></section>
<section><h2>The quarter in three numbers</h2><svg viewBox="0 0 600 150" style="width:min(44rem,100%)" role="img" aria-label="Revenue plus 18 percent, repeat orders 41 percent, returns 3 percent"><g fill="#fff" font-family="system-ui" font-size="54" font-weight="650"><text x="0" y="62">+18%</text><text x="215" y="62">41%</text><text x="430" y="62">3%</text></g><g fill="#9aa3ba" font-family="system-ui" font-size="17"><text x="0" y="98">revenue</text><text x="215" y="98">repeat orders</text><text x="430" y="98">returns</text></g></svg></section>
<section><h2>Where it came from</h2><svg viewBox="0 0 640 250" style="width:min(50rem,100%)" role="img" aria-label="Repeat buyers grew every month, new buyers stayed level"><g fill="#f0956a"><rect x="40" y="130" width="70" height="80" rx="6"/><rect x="250" y="92" width="70" height="118" rx="6"/><rect x="460" y="40" width="70" height="170" rx="6"/></g><g fill="#4d67fb"><rect x="120" y="140" width="70" height="70" rx="6"/><rect x="330" y="136" width="70" height="74" rx="6"/><rect x="540" y="138" width="70" height="72" rx="6"/></g><g fill="#9aa3ba" font-family="system-ui" font-size="17"><text x="92" y="238">July</text><text x="292" y="238">August</text><text x="490" y="238">September</text></g></svg><p><strong style="color:#f0956a">Repeat</strong> grew every month. <strong style="color:#8ea0ff">New</strong> stayed level.</p></section>
<section><h2>What we learned</h2><ul><li>The refill reminder brings people back in week five</li><li>Free shipping did not change much</li><li>Photos by customers sell better than ours</li></ul></section>
<section><h2>Next quarter</h2><ul><li>Reminders for every product</li><li>One page of customer photos</li><li>Stop the shipping offer</li></ul></section>"##;

const SKY: &str = r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Night sky</title><style>html,body{margin:0;height:100%;overflow:hidden;background:#0b0f33;color:#e8eaff;font:15px system-ui}canvas{display:block;touch-action:none;cursor:crosshair}aside{position:fixed;left:16px;bottom:16px;display:flex;gap:8px;align-items:center}button{min-height:40px;padding:0 14px;border:1px solid #ffffff33;border-radius:10px;background:#ffffff14;color:inherit;font:inherit;cursor:pointer}p{position:fixed;top:16px;left:18px;margin:0;opacity:.8}</style></head><body><p>Connect the stars. Tap one, then the next.</p><canvas></canvas><aside><button id="u">Undo</button><button id="c">Clear</button></aside><script>
const c=document.querySelector("canvas"),x=c.getContext("2d");let W,H,stars=[],lines=[],last=null,t=0,shoot=null;
const rnd=(s=>()=>(s=Math.sin(s*127.1+3.7)*43758.5453,s-=Math.floor(s)))(.42);
for(let i=0;i<170;i++)stars.push({x:rnd(),y:rnd(),r:.5+rnd()*rnd()*2.6,p:rnd()*6});
function fit(){W=c.width=innerWidth*devicePixelRatio;H=c.height=innerHeight*devicePixelRatio;c.style.width=innerWidth+"px";c.style.height=innerHeight+"px"}addEventListener("resize",fit);fit();
const save=()=>caius.storage.set("lines",JSON.stringify(lines)).catch(()=>{});
caius.storage.get("lines").then(v=>{if(v)lines=JSON.parse(v)}).catch(()=>{});
function draw(){t+=.016;const g=x.createLinearGradient(0,0,W*.4,H);g.addColorStop(0,"#0a1140");g.addColorStop(.55,"#1c1f6b");g.addColorStop(1,"#4a35a8");x.fillStyle=g;x.fillRect(0,0,W,H);const d=devicePixelRatio;
x.strokeStyle="#cdd6ffaa";x.lineWidth=1.2*d;for(const[a,b]of lines){x.beginPath();x.moveTo(stars[a].x*W,stars[a].y*H);x.lineTo(stars[b].x*W,stars[b].y*H);x.stroke()}
stars.forEach((s,i)=>{const a=.55+.45*Math.sin(t*1.6+s.p);x.globalAlpha=i===last?1:a;x.fillStyle="#fff";x.beginPath();x.arc(s.x*W,s.y*H,(i===last?s.r+2.5:s.r)*d,0,7);x.fill()});x.globalAlpha=1;
const px=W*.82,py=H*.7,R=Math.min(W,H)*.075;x.fillStyle="#f0956a";x.beginPath();x.arc(px,py,R,0,7);x.fill();x.strokeStyle="#ffd9c4";x.lineWidth=3*d;x.beginPath();x.ellipse(px,py,R*1.8,R*.42,-.35,-.35,3.5);x.stroke();
if(!shoot&&Math.random()<.003)shoot={x:Math.random()*W,y:Math.random()*H*.4,l:1};if(shoot){x.strokeStyle=`rgba(255,255,255,${shoot.l})`;x.lineWidth=2*d;x.beginPath();x.moveTo(shoot.x,shoot.y);x.lineTo(shoot.x-90*d,shoot.y-34*d);x.stroke();shoot.x+=16*d;shoot.y+=6*d;shoot.l-=.025;if(shoot.l<=0)shoot=null}
requestAnimationFrame(draw)}draw();
c.onpointerdown=e=>{let b=-1,m=34;stars.forEach((s,i)=>{const d=Math.hypot(s.x*innerWidth-e.clientX,s.y*innerHeight-e.clientY)-s.r*2;if(d<m){m=d;b=i}});if(b<0){last=null;return}if(last!==null&&last!==b){lines.push([last,b]);save()}last=b};
u.onclick=()=>{lines.pop();last=null;save()};document.querySelector("#c").onclick=()=>{lines=[];last=null;save()}
</script></body></html>"##;

const CHECKOUT: &str = r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Checkout</title><style>*{box-sizing:border-box}body{margin:0;background:#f6f4ff;color:#1f1a38;font:16px/1.45 system-ui}main{max-width:940px;margin:auto;padding:32px 20px;display:grid;grid-template-columns:1fr 340px;gap:28px}h1{font-size:28px;letter-spacing:-.02em;margin:0 0 18px;grid-column:1/-1}fieldset,aside{border:0;margin:0 0 16px;padding:20px;background:#fff;border-radius:18px;box-shadow:0 1px 2px #1f1a3814}legend{float:left;font-weight:650;margin-bottom:12px}legend+*{clear:both}label{display:block;font-size:14px;color:#5d5778;margin-bottom:12px}input{display:block;width:100%;margin-top:4px;min-height:46px;padding:0 14px;border:1px solid #d9d4ee;border-radius:11px;font:inherit;color:#1f1a38}input:focus{outline:3px solid #6a4dfb44;border-color:#6a4dfb}.two{display:grid;grid-template-columns:1fr 1fr;gap:12px}.ship{display:flex;gap:10px;align-items:center;padding:12px 14px;border:1px solid #d9d4ee;border-radius:11px;margin-bottom:8px;color:inherit}.ship:has(:checked){border-color:#6a4dfb;background:#f4f1ff}.ship input{width:18px;min-height:18px;margin:0;accent-color:#6a4dfb}.ship b{margin-left:auto}aside{position:sticky;top:20px;align-self:start}.item{display:flex;gap:12px;align-items:center;margin-bottom:14px}.item i{width:56px;height:56px;border-radius:14px;background:linear-gradient(140deg,#8b73ff,#f2b89d)}.item b{margin-left:auto}dl{display:grid;grid-template-columns:1fr auto;gap:8px;margin:0;border-top:1px solid #ece8f8;padding-top:14px}dd{margin:0;text-align:right}.sum{font-weight:700;font-size:19px}button{width:100%;min-height:52px;margin-top:16px;border:0;border-radius:14px;background:#5b3df5;color:#fff;font:650 17px system-ui;cursor:pointer}button:hover{background:#4a2ee0}small{display:block;text-align:center;color:#7a7495;margin-top:10px}@media(max-width:760px){main{grid-template-columns:1fr}aside{position:static}}</style></head><body><main><h1>Checkout</h1><form onsubmit="event.preventDefault();done()"><fieldset><legend>Where should it go?</legend><label>Name<input required autocomplete="name"></label><label>Street and number<input required autocomplete="street-address"></label><div class="two"><label>Postcode<input required autocomplete="postal-code"></label><label>City<input required autocomplete="address-level2"></label></div></fieldset><fieldset><legend>Delivery</legend><div><label class="ship"><input type="radio" name="s" value="0" checked>In 3 to 5 days<b>Free</b></label><label class="ship"><input type="radio" name="s" value="6">Tomorrow<b>6.00</b></label></div></fieldset><button>Pay <span id="p">52.00</span></button><small>You can return everything for 30 days.</small></form><aside><div class="item"><i></i><span>Stoneware cup<br><small style="text-align:left;margin:0">Lilac, 2 pieces</small></span><b>36.00</b></div><div class="item"><i style="background:linear-gradient(140deg,#f2b89d,#ffd97a)"></i><span>Linen towel</span><b>16.00</b></div><dl><dt>Items</dt><dd>52.00</dd><dt>Delivery</dt><dd id="d">Free</dd><dt class="sum">Total</dt><dd class="sum" id="t">52.00</dd></dl></aside></main><script>document.querySelectorAll("[name=s]").forEach(r=>r.onchange=()=>{const s=+r.value,t=(52+s).toFixed(2);d.textContent=s?s.toFixed(2):"Free";document.querySelector("#t").textContent=t;p.textContent=t});function done(){document.querySelector("form").innerHTML="<fieldset><legend>Thank you</legend><p>This is a design, so nothing was ordered.</p></fieldset>"}</script></body></html>"##;

const HABITS: &str = r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Habits</title><style>*{box-sizing:border-box}body{margin:0;min-height:100vh;background:#04695a;color:#eafff8;font:16px/1.4 system-ui}main{max-width:560px;margin:auto;padding:28px 18px}h1{margin:0;font-size:30px;letter-spacing:-.02em}header p{margin:2px 0 22px;color:#a9e6d6}article{background:#ffffff14;border-radius:18px;padding:16px;margin-bottom:12px}.top{display:flex;align-items:center;gap:10px}.top b{flex:1;font-size:17px;overflow-wrap:anywhere}.top button{border:0;background:none;color:#a9e6d6;font-size:20px;width:40px;height:40px;cursor:pointer}.streak{font-size:14px;color:#ffd36b;font-weight:600}.days{display:grid;grid-template-columns:repeat(7,1fr);gap:8px;margin-top:12px}.days button{aspect-ratio:1;border:0;border-radius:50%;background:#ffffff1c;color:#cdeee4;font:600 13px system-ui;cursor:pointer;transition:transform .15s,background .15s}.days button:active{transform:scale(.88)}.days .on{background:#ffb938;color:#4a2d00}.days .today{outline:2px solid #eafff8;outline-offset:2px}form{display:flex;gap:8px;margin-top:18px}input{flex:1;min-height:48px;border:0;border-radius:14px;padding:0 16px;font:inherit;background:#eafff8;color:#063c34;min-width:0}form button{border:0;border-radius:14px;padding:0 20px;background:#ffb938;color:#4a2d00;font:650 16px system-ui;cursor:pointer}</style></head><body><main><header><h1>Habits</h1><p id="s"></p></header><section id="l"></section><form><input placeholder="A new habit" aria-label="A new habit" maxlength="60" required><button>Add</button></form></main><script>
const day=n=>{const d=new Date();d.setDate(d.getDate()-n);return d.toISOString().slice(0,10)};
let h=[{n:"Read 10 pages",d:Object.fromEntries([1,2,3,4,5,6,7,8,9,10,11,12].map(i=>[day(i),1]))},{n:"Walk outside",d:Object.fromEntries([1,2,4].map(i=>[day(i),1]))}];
const save=()=>caius.storage.set("habits",JSON.stringify(h)).catch(()=>{});
const streak=x=>{let n=x.d[day(0)]?0:1,c=0;while(x.d[day(n++)])c++;return c};
function show(){l.replaceChildren(...h.map((x,i)=>{const a=document.createElement("article"),t=document.createElement("div");t.className="top";const b=document.createElement("b");b.textContent=x.n;const f=document.createElement("span");f.className="streak";f.textContent=streak(x)?streak(x)+"-day streak":"";const r=document.createElement("button");r.textContent="×";r.setAttribute("aria-label","Remove "+x.n);r.onclick=()=>{h.splice(i,1);save();show()};t.append(b,f,r);const w=document.createElement("div");w.className="days";for(let n=6;n>=0;n--){const k=day(n),q=document.createElement("button");q.textContent=new Date(k+"T12:00").toLocaleDateString(undefined,{weekday:"narrow"});q.className=(x.d[k]?"on ":"")+(n?"":"today");q.setAttribute("aria-pressed",!!x.d[k]);q.setAttribute("aria-label",x.n+", "+k);q.onclick=()=>{x.d[k]?delete x.d[k]:x.d[k]=1;save();show()};w.append(q)}a.append(t,w);return a}));const o=h.filter(x=>x.d[day(0)]).length;s.textContent=o+" of "+h.length+" done today"}
document.querySelector("form").onsubmit=e=>{e.preventDefault();const f=e.target[0];h.push({n:f.value.trim(),d:{}});f.value="";save();show()};
show();caius.storage.get("habits").then(v=>{if(v){h=JSON.parse(v);show()}}).catch(()=>{});
</script></body></html>"##;

const TIMER: &str = r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Focus timer</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;background:#14110f;color:#f6ede4;font:16px system-ui;text-align:center}svg{width:min(74vw,320px);transform:rotate(-90deg)}circle{fill:none;stroke-width:7;stroke:#ffffff14}#a{stroke:#ff8a5c;stroke-linecap:round;stroke-dasharray:283;transition:stroke-dashoffset .3s linear}.b #a{stroke:#6fd3a8}.c{position:relative}.c div{position:absolute;inset:0;display:grid;place-content:center}#t{font:600 62px/1 ui-rounded,system-ui;font-variant-numeric:tabular-nums;letter-spacing:-.03em}#m{color:#b9aa9c;margin-top:6px}button{min-height:48px;padding:0 24px;margin:22px 4px 0;border:0;border-radius:14px;background:#ff8a5c;color:#2b1206;font:650 16px system-ui;cursor:pointer}button+button{background:#ffffff14;color:inherit}#r{color:#b9aa9c}</style></head><body><main><div class="c"><svg viewBox="0 0 100 100"><circle cx="50" cy="50" r="45"/><circle id="a" cx="50" cy="50" r="45"/></svg><div><span id="t"></span><span id="m"></span></div></div><button id="g">Start</button><button id="z">Reset</button><p id="r"></p></main><script>
let on=false,rest=false,end=0,left=25*60e3,n=0;const full=()=>(rest?5:25)*60e3;
function show(){const s=Math.ceil(left/1e3);t.textContent=String(s/60|0).padStart(2,"0")+":"+String(s%60).padStart(2,"0");m.textContent=rest?"Break":"Focus";a.style.strokeDashoffset=283*(1-left/full());document.body.className=rest?"b":"";g.textContent=on?"Pause":"Start";r.textContent=n?n+(n===1?" round":" rounds")+" finished today":"No rounds yet today"}
setInterval(()=>{if(!on)return;left=end-Date.now();if(left<=0){if(!rest){n++;caius.storage.set("n "+new Date().toDateString(),String(n)).catch(()=>{})}rest=!rest;left=full();end=Date.now()+left}show()},200);
g.onclick=()=>{on=!on;end=Date.now()+left;show()};z.onclick=()=>{on=false;rest=false;left=full();show()};caius.storage.get("n "+new Date().toDateString()).then(v=>{n=+v||0;show()}).catch(()=>{});show()
</script></body></html>"##;

#[cfg(test)]
mod tests {
    use super::ALL;

    #[test]
    fn every_example_is_a_page_of_its_own() {
        for i in &ALL {
            let p = crate::artifact::page(i.kind, i.name, i.body);
            assert!(p.starts_with("<!doctype html>") && p.ends_with("</html>"), "{}", i.name);
            assert!(!i.body.contains("localStorage"), "{} must use its own storage", i.name);
        }
    }
}
