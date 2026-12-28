//! Real-engine graphics compatibility contracts. Synthetic, literal loopback,
//! no external URLs, file loads, driver changes or production options.
use super::{Bench, NoWaker};
use nimbo::engine::{self, EngineOptions, Host, ShieldRules};
use nimbo::shield::Shield;
use servo::{JSValue, RenderingContext, SoftwareRenderingContext};
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use url::Url;
use winit::dpi::PhysicalSize;

const CSS: &str = r#"<!doctype html><meta charset="utf-8"><title>nimbo CSS fixture</title>
<style>
html,body{margin:0;padding:0;width:100%;height:100%;overflow:hidden;background:rgb(12,24,36)}
#grid{position:absolute;left:10px;top:10px;display:grid;width:110px;height:80px;
 grid-template-columns:40px 60px;grid-template-rows:30px 40px;column-gap:10px;row-gap:10px}
#g1{background:rgb(200,20,40)}#g2{background:rgb(20,180,60)}
#g3{background:rgb(30,60,220)}#g4{background:rgb(220,180,20)}
#flex{position:absolute;left:140px;top:10px;display:flex;width:100px;height:30px;gap:10px}
#f1{flex:0 0 30px;background:rgb(180,30,160)}
#f2{flex:1 1 0;min-width:0;background:rgb(20,160,180)}
</style>
<div id="grid"><div id="g1"></div><div id="g2"></div><div id="g3"></div><div id="g4"></div></div>
<div id="flex"><div id="f1"></div><div id="f2"></div></div>"#;

const CANVAS: &str = r#"<!doctype html><meta charset="utf-8"><title>nimbo Canvas fixture</title>
<style>html,body{margin:0;width:100%;height:100%;overflow:hidden;background:rgb(12,24,36)}
canvas{position:absolute;display:block;left:20px;top:20px;width:96px;height:64px}</style>
<canvas id="canvas" width="96" height="64"></canvas>
<script>
const canvas=document.getElementById('canvas');
window.qaCanvas=canvas.getContext('2d');
if(window.qaCanvas){
 const context=window.qaCanvas;
 context.fillStyle='rgb(200,32,45)';context.fillRect(0,0,48,64);
 context.fillStyle='rgb(10,120,220)';context.fillRect(48,0,48,64);
 const patch=context.createImageData(8,8);
 for(let i=0;i<patch.data.length;i+=4){
   patch.data[i]=20;patch.data[i+1]=200;patch.data[i+2]=90;patch.data[i+3]=255;
 }
 context.putImageData(patch,10,10);
 context.clearRect(70,44,8,8);
}
</script>"#;

const SVG: &str = r#"<!doctype html><meta charset="utf-8"><title>nimbo SVG fixture</title>
<style>html,body{margin:0;width:100%;height:100%;overflow:hidden;background:rgb(12,24,36)}
svg{position:absolute;display:block;left:20px;top:20px;width:100px;height:80px}</style>
<svg id="vector" xmlns="http://www.w3.org/2000/svg" width="100" height="80" viewBox="0 0 100 80">
 <rect id="background" x="0" y="0" width="100" height="80" fill="rgb(20,100,210)"/>
 <circle id="circle" cx="30" cy="30" r="18" fill="rgb(240,40,50)"/>
</svg>
<script>
const vector=document.getElementById('vector');
const square=document.createElementNS('http://www.w3.org/2000/svg','rect');
square.setAttribute('id','dynamic');
square.setAttribute('x','65');square.setAttribute('y','40');
square.setAttribute('width','25');square.setAttribute('height','20');
square.setAttribute('fill','rgb(35,190,80)');
vector.appendChild(square);
</script>"#;

#[derive(Clone, Copy)]
enum Case {
    Css,
    Canvas,
    Svg,
    SvgNoXmlns,
}

impl Case {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "css" => Some(Self::Css),
            "canvas" => Some(Self::Canvas),
            "svg" => Some(Self::Svg),
            "svg-no-xmlns" => Some(Self::SvgNoXmlns),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Css => "css",
            Self::Canvas => "canvas",
            Self::Svg => "svg",
            Self::SvgNoXmlns => "svg-no-xmlns",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Css => "nimbo CSS fixture",
            Self::Canvas => "nimbo Canvas fixture",
            Self::Svg | Self::SvgNoXmlns => "nimbo SVG fixture",
        }
    }

    fn html(self) -> String {
        match self {
            Self::Css => CSS.to_owned(),
            Self::Canvas => CANVAS.to_owned(),
            Self::Svg => SVG.to_owned(),
            // Paired control for Servo issue #50993. Keep the original
            // explicit-namespace SVG case as an independent required gate.
            Self::SvgNoXmlns => SVG.replace(" xmlns=\"http://www.w3.org/2000/svg\"", ""),
        }
    }
}

/// Exactly one HTML route, no arbitrary path lookup. Bounded request reads
/// and explicit listener ownership; no DNS resolution.
struct Fixture {
    url: String,
    gets: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Fixture {
    fn start(html: String) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/fixture", listener.local_addr().unwrap());
        let gets = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let gets = gets.clone();
            let stop = stop.clone();
            thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => answer(stream, &html, &gets),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(_) => break,
                    }
                }
            })
        };
        Self {
            url,
            gets,
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn answer(mut stream: TcpStream, html: &str, gets: &AtomicUsize) {
    if let Err(error) = stream
        .set_nonblocking(false)
        .and_then(|_| stream.set_read_timeout(Some(Duration::from_secs(2))))
        .and_then(|_| stream.set_write_timeout(Some(Duration::from_secs(2))))
    {
        eprintln!("graphics fixture socket setup failed: {error}");
        return;
    }
    let requested_path = {
        let mut reader = BufReader::new((&mut stream).take(8192));
        let mut line = String::new();
        if reader.read_line(&mut line).ok().unwrap_or(0) == 0 {
            return;
        }
        let mut words = line.split_whitespace();
        if words.next() != Some("GET") {
            return;
        }
        let Some(path) = words.next().map(str::to_owned) else {
            return;
        };
        let mut complete = false;
        for _ in 0..64 {
            line.clear();
            if reader.read_line(&mut line).ok().unwrap_or(0) == 0 {
                return;
            }
            if line.trim_end().is_empty() {
                complete = true;
                break;
            }
        }
        if !complete {
            return;
        }
        path
    };
    let (status, body) = if requested_path == "/fixture" {
        gets.fetch_add(1, Ordering::AcqRel);
        ("200 OK", html)
    } else {
        ("404 Not Found", "")
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Run each graphics category in a fresh instance of this test executable.
/// A failed Canvas backend must not hide CSS/SVG results or core network tests.
pub(super) fn all() {
    assert!(!nimbo::gate::public_web(), "graphics QA must remain loopback-only");
    let executable = std::env::current_exe().expect("locate this test executable");
    let mut failures = Vec::new();
    for case in [Case::Css, Case::Canvas, Case::Svg, Case::SvgNoXmlns] {
        let arg = format!("--render-contract-{}", case.name());
        println!("graphics contract: running {}", case.name());
        let result = std::process::Command::new(&executable).arg(arg).status();
        match result {
            Ok(status) if status.success() => println!("graphics contract: {} PASS", case.name()),
            other => {
                println!("graphics contract: {} FAIL: {other:?}", case.name());
                failures.push(case.name());
            }
        }
    }
    assert!(failures.is_empty(), "graphics categories failed: {failures:?}");
}

pub(super) fn exercise(name: &str) {
    let case = Case::parse(name).expect("unknown graphics contract");
    assert!(!nimbo::gate::public_web(), "graphics QA must remain loopback-only");
    let fixture = Fixture::start(case.html());
    let context = Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(320, 240)).unwrap());
    context.make_current().unwrap();
    let host = Host::new(
        context.clone(),
        Shield::new(std::iter::empty::<String>()),
        ShieldRules::default(),
        false,
    );
    let servo = engine::start(
        EngineOptions {
            data: None,
            multiprocess: true,
        },
        Box::new(NoWaker),
        &host,
    );
    let bench = Bench {
        servo,
        host,
        blocked: Cell::default(),
        popups: Cell::default(),
        found: Cell::default(),
        opened: RefCell::default(),
        locked: RefCell::default(),
        complete: Cell::default(),
    };
    let view = bench
        .host
        .open(&bench.servo, Url::parse(&fixture.url).unwrap());
    bench.spin(case.title(), |_| {
        bench.complete.get() && view.page_title().as_deref() == Some(case.title())
    });
    assert_eq!(fixture.gets.load(Ordering::Acquire), 1, "original fixture GET");

    match case {
        Case::Css => {
            let geometry = bench.script(
                &view,
                r#"['g1','g2','g3','g4','f1','f2'].map(id=>{
                    const r=document.getElementById(id).getBoundingClientRect();
                    return [r.x,r.y,r.width,r.height].join(',');
                }).join(';')"#,
            );
            assert_eq!(
                geometry,
                JSValue::String(
                    "10,10,40,30;60,10,60,30;10,50,40,40;60,50,60,40;140,10,30,30;180,10,60,30"
                        .into()
                ),
                "CSS grid/flex measured geometry"
            );
            bench.shows(
                &view,
                &*context,
                &[
                    (20, 20, [200, 20, 40]),
                    (70, 20, [20, 180, 60]),
                    (20, 60, [30, 60, 220]),
                    (70, 60, [220, 180, 20]),
                    (55, 20, [12, 24, 36]),
                    (20, 45, [12, 24, 36]),
                    (150, 20, [180, 30, 160]),
                    (175, 20, [12, 24, 36]),
                    (190, 20, [20, 160, 180]),
                ],
            );
            println!("ok: CSS grid and flex item geometry, gap and compositor pixels");
        }
        Case::Canvas => {
            assert_eq!(
                bench.script(&view, "Boolean(window.qaCanvas)"),
                JSValue::Boolean(true),
                "CanvasRenderingContext2D unavailable"
            );
            let rgba = bench.script(
                &view,
                r#"[[2,2],[52,2],[12,12],[72,46]].map(([x,y])=>
                    Array.from(window.qaCanvas.getImageData(x,y,1,1).data).join(',')
                ).join(';')"#,
            );
            assert_eq!(
                rgba,
                JSValue::String("200,32,45,255;10,120,220,255;20,200,90,255;0,0,0,0".into()),
                "Canvas 2D fillRect, putImageData and clearRect readback"
            );
            bench.shows(
                &view,
                &*context,
                &[
                    (25, 25, [200, 32, 45]),
                    (90, 25, [10, 120, 220]),
                    (32, 32, [20, 200, 90]),
                    (92, 66, [12, 24, 36]),
                    (130, 25, [12, 24, 36]),
                ],
            );
            println!("ok: Canvas 2D RGBA readback and transparent compositor pixels");
        }
        Case::Svg | Case::SvgNoXmlns => {
            let dom = bench.script(
                &view,
                r#"(()=>{
                    const svg=document.getElementById('vector');
                    const circle=document.getElementById('circle');
                    const dynamic=document.getElementById('dynamic');
                    const r=svg.getBoundingClientRect();
                    return [svg.namespaceURI,circle.localName,circle.getAttribute('r'),
                        dynamic.namespaceURI,dynamic.localName,dynamic.parentNode===svg,
                        dynamic.getAttribute('width'),[r.x,r.y,r.width,r.height].join(',')].join('|');
                })()"#,
            );
            assert_eq!(
                dom,
                JSValue::String(
                    "http://www.w3.org/2000/svg|circle|18|http://www.w3.org/2000/svg|rect|true|25|20,20,100,80"
                        .into()
                ),
                "SVG parsed namespace, dynamic createElementNS and layout"
            );
            println!("ok: SVG DOM namespace, dynamic append and outer bounds");
            bench.shows(
                &view,
                &*context,
                &[
                    (24, 24, [20, 100, 210]),
                    (50, 50, [240, 40, 50]),
                    (95, 70, [35, 190, 80]),
                    (130, 25, [12, 24, 36]),
                ],
            );
            println!("ok: inline SVG parsed/dynamic DOM and rect/circle compositor pixels");
        }
    }
    assert_eq!(fixture.gets.load(Ordering::Acquire), 1, "unexpected repeated fixture GET");
}
