//! Draws the scene straight through Direct3D 11.
use crate::{party, trophies};
use crate::{life, life::{Fall, Herd}, math::*, scene::*, tex, tex::Image, world::*};
use std::{collections::HashMap, path::Path};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct3D::*, Direct3D11::*, Dxgi::Common::*, Dxgi::*},
    },
    core::*,
};

#[repr(C)]
struct Frame {
    vp: M4,
    sun_vp: M4,
    cam_rot: M4,
    cam: [f32; 4],
    sun_dir: [f32; 4],
    sun: [f32; 4],
    ambient: [f32; 4],
    shade: [f32; 4],
    lamp_at: [[f32; 4]; 3],
    lamp: [[f32; 4]; 3],
    high: [f32; 4],
    low: [f32; 4],
    warm: [f32; 4],
    lens: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Obj {
    world: M4,
    tint: [f32; 4],
    ring: [f32; 4],
    uv: [f32; 4],
}

/// As many as `bits` in the shader.
const BITS: usize = 48;
struct Buf(ID3D11Buffer, u32);
#[derive(Default)]
struct Prizes {
    mask: u16,
    spots: Vec<(usize, [i32; 3])>,
}
struct Isle {
    land: Option<Buf>,
    water: Option<Buf>,
    falls: Option<Buf>,
    herd: Herd,
    tops: Vec<i8>,
    prizes: Prizes,
}
/// The picture is drawn in this many strips, one below the other, so the smooth-edged copy only needs the room of one.
const STRIPS: u32 = 4;
struct Targets {
    colour: ID3D11Texture2D,
    /// One strip with its edges smoothed, on its way to the window.
    strip: ID3D11Texture2D,
    shadow: (Option<ID3D11DepthStencilView>, Srv),
    rtv: Option<ID3D11RenderTargetView>,
    dsv: Option<ID3D11DepthStencilView>,
    size: (u32, u32),
}
type Srv = Option<ID3D11ShaderResourceView>;

/// How many quads one call draws: as many as small indices reach.
const QUADS: u32 = 16384;
/// The most tiles at once. The texture grows with what the islands shown so far use.
const LAYERS: u32 = 512;
const SHADOW: u32 = 1536;
const SHADERS: [&[u8]; 9] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/psShadow.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psBlock.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psSkin.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psWater.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psPortal.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psCloud.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psCard.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psSky.cso")),
    include_bytes!(concat!(env!("OUT_DIR"), "/psBits.cso")),
];
#[derive(Clone, Copy)]
enum Ps {
    Shadow,
    Block,
    Skin,
    Water,
    Portal,
    Cloud,
    Card,
    Sky,
    Bits,
}

pub struct Gfx {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub swap: IDXGISwapChain1,
    vs: [Option<ID3D11VertexShader>; 4],
    ps: Vec<Option<ID3D11PixelShader>>,
    layout: Option<ID3D11InputLayout>,
    frame: Option<ID3D11Buffer>,
    obj: Option<ID3D11Buffer>,
    bits: Option<ID3D11Buffer>,
    quads: Option<ID3D11Buffer>,
    solid: Option<ID3D11RasterizerState>,
    slanted: Option<ID3D11RasterizerState>,
    write: Option<ID3D11DepthStencilState>,
    read: Option<ID3D11DepthStencilState>,
    none: Option<ID3D11DepthStencilState>,
    blend: [Option<ID3D11BlendState>; 3], // cut-out, over, screen
    samplers: [Option<ID3D11SamplerState>; 3],
    tile_tex: Option<(ID3D11Texture2D, u32)>,
    tile_srv: Srv,
    /// Whether the shadows are from the last picture: while all is calm, every second one will do.
    stale: bool,
    /// How many shaders are made, and how many parts of the picture have been drawn before: see `warm`.
    made: usize,
    steps: u32,
    /// Samples a pixel, for smooth edges: 2, and 4 in photos.
    samples: u32,
    targets: Option<Targets>,
    tiles: Tiles,
    uploaded: usize,
    /// Whether the game's textures are here, looked up once.
    there: Option<bool>,
    isles: HashMap<String, Isle>,
    textures: HashMap<String, Srv>,
    pub drawn: HashMap<String, Image>,
    limbs: Vec<Buf>, // six limbs, inner and outer, wide then slim
    cape: Buf,
    block: Buf,
    card: Buf,
    clouds: Option<Buf>,
    /// Each kind of animal's parts, and whether a part wears its second picture.
    beasts: HashMap<&'static str, Vec<Option<(Buf, bool)>>>,
    trophies: HashMap<usize, Buf>,
    number: Option<Buf>,
    curtain: Option<Buf>,
    /// The dressing room, and one fold of its curtain.
    room: Option<[Buf; 2]>,
    /// For an install: the track, the cart's wall and floor, and the blocks it brings.
    freight: Option<([Buf; 3], Vec<Buf>)>,
    clock: f32,
    dir: std::path::PathBuf,
}

/// Where the New Year's number floats, and which way it faces.
const NUMBER: (V3, f32) = ([-12.0, 6.2, -23.0], -24.0);
fn made<T>(o: Option<T>) -> Result<T> {
    o.ok_or_else(|| Error::from(E_FAIL))
}

/// The graphics driver, opened. Loading it is most of the time Overgrove takes to open, so it may happen beside the rest.
pub struct Device(ID3D11Device, ID3D11DeviceContext);
// Only one thread at a time ever has it: it is made on one and given away.
unsafe impl Send for Device {}
impl Device {
    pub fn open(hardware_gpu: bool) -> Result<Device> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            // The driver's helper threads keep about 18 MB of buffers, and a scene this small doesn't need them.
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
            let make = |kind, dev: &mut _, ctx: &mut _| D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(dev), None, Some(ctx));
            // Without a usable graphics driver, Windows' own software renderer still shows the launcher.
            if !hardware_gpu || make(D3D_DRIVER_TYPE_HARDWARE, &mut dev, &mut ctx).is_err() {
                make(D3D_DRIVER_TYPE_WARP, &mut dev, &mut ctx)?;
            }
            Ok(Device(made(dev)?, made(ctx)?))
        }
    }
}

impl Gfx {
    pub fn new(hwnd: HWND, dir: &Path, Device(dev, ctx): Device) -> Result<Gfx> {
        unsafe {
            let dx: IDXGIDevice1 = dev.cast()?;
            dx.SetMaximumFrameLatency(1)?;
            let factory: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
            let swap = factory.CreateSwapChainForHwnd(&dev, hwnd, &DXGI_SWAP_CHAIN_DESC1 { Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, Scaling: DXGI_SCALING_NONE, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, ..Default::default() }, None, None)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;

            let constants = |size: usize| -> Result<Option<ID3D11Buffer>> {
                let mut b = None;
                // Not DEFAULT: Intel's driver reserves 2 MB for each of those.
                dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }, None, Some(&mut b))?;
                Ok(b)
            };
            let raster = |bias: i32, slope: f32| -> Result<Option<ID3D11RasterizerState>> {
                let mut r = None;
                dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthBias: bias, SlopeScaledDepthBias: slope, DepthClipEnable: (bias == 0).into(), MultisampleEnable: true.into(), ..Default::default() }, Some(&mut r))?;
                Ok(r)
            };
            let depth = |on: bool, write: bool| -> Result<Option<ID3D11DepthStencilState>> {
                let mut d = None;
                dev.CreateDepthStencilState(&D3D11_DEPTH_STENCIL_DESC { DepthEnable: on.into(), DepthWriteMask: if write { D3D11_DEPTH_WRITE_MASK_ALL } else { D3D11_DEPTH_WRITE_MASK_ZERO }, DepthFunc: D3D11_COMPARISON_LESS_EQUAL, ..Default::default() }, Some(&mut d))?;
                Ok(d)
            };
            let blend = |cover: bool, src: D3D11_BLEND, dst: D3D11_BLEND| -> Result<Option<ID3D11BlendState>> {
                let mut d = D3D11_BLEND_DESC { AlphaToCoverageEnable: cover.into(), ..Default::default() };
                d.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: (!cover).into(), SrcBlend: src, DestBlend: dst, BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_ONE, BlendOpAlpha: D3D11_BLEND_OP_ADD, RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 };
                let mut b = None;
                dev.CreateBlendState(&d, Some(&mut b))?;
                Ok(b)
            };
            let sampler = |filter, compare, bias: f32| -> Result<Option<ID3D11SamplerState>> {
                let c = D3D11_TEXTURE_ADDRESS_CLAMP;
                let mut s = None;
                dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: filter, AddressU: c, AddressV: c, AddressW: c, MipLODBias: bias, ComparisonFunc: compare, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut s))?;
                Ok(s)
            };
            // Every mesh is quads, so they share one index buffer.
            let idx: Vec<u16> = (0..QUADS as u16).flat_map(|q| [0, 1, 2, 0, 2, 3].map(|k| q * 4 + k)).collect();
            let mut quads = None;
            dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: idx.len() as u32 * 2, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32, ..Default::default() }, Some(&D3D11_SUBRESOURCE_DATA { pSysMem: idx.as_ptr() as _, ..Default::default() }), Some(&mut quads))?;
            drop(idx);

            let mut tiles = Tiles::default();
            let obsidian = tiles.id("obsidian");
            let mut limbs = Vec::new();
            for slim in [false, true] {
                for outer in [false, true] {
                    for p in [Limb::Head, Limb::Body, Limb::ArmR, Limb::ArmL, Limb::LegR, Limb::LegL] {
                        limbs.push(made(upload(&dev, &Mesh::limb(p, slim, outer))?)?);
                    }
                }
            }
            Ok(Gfx {
                vs: [None, None, None, None], ps: vec![], layout: None,
                frame: constants(size_of::<Frame>())?,
                obj: constants(size_of::<Obj>())?, bits: constants(size_of::<[[[f32; 4]; 5]; BITS]>())?,
                quads,
                solid: raster(0, 0.0)?,
                slanted: raster(40, 1.6)?,
                write: depth(true, true)?,
                read: depth(true, false)?,
                none: depth(false, false)?,
                blend: [blend(true, D3D11_BLEND_ONE, D3D11_BLEND_ZERO)?, blend(false, D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA)?, blend(false, D3D11_BLEND_ONE, D3D11_BLEND_INV_SRC_COLOR)?],
                samplers: [sampler(D3D11_FILTER_MIN_LINEAR_MAG_POINT_MIP_LINEAR, D3D11_COMPARISON_NEVER, -0.4)?, sampler(D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_COMPARISON_NEVER, 0.0)?, sampler(D3D11_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT, D3D11_COMPARISON_LESS_EQUAL, 0.0)?],
                tile_tex: None, tile_srv: None, stale: false, samples: 2, targets: None, tiles, uploaded: 0, there: None, made: 0, steps: 0, isles: HashMap::new(), textures: HashMap::new(), drawn: HashMap::new(), limbs,
                cape: made(upload(&dev, &Mesh::cape())?)?,
                block: made(upload(&dev, &Mesh::block(obsidian))?)?,
                card: made(upload(&dev, &Mesh::card([0, 0, 1, 1]))?)?,
                clouds: None, trophies: HashMap::new(), number: None, beasts: HashMap::new(), curtain: None, room: None, freight: None, clock: 0.0, dir: dir.into(), dev, ctx, swap,
            })
        }
    }

    /// On the first start after an install the driver takes up to a second over the shaders. So they are made a few at a time
    /// while the pages already answer, and a picture without the world never needs them. True once all are here.
    pub fn warm(&mut self) -> Result<bool> {
        let vsb: [&[u8]; 4] = [include_bytes!(concat!(env!("OUT_DIR"), "/vsMain.cso")), include_bytes!(concat!(env!("OUT_DIR"), "/vsShadow.cso")), include_bytes!(concat!(env!("OUT_DIR"), "/vsSky.cso")), include_bytes!(concat!(env!("OUT_DIR"), "/vsBits.cso"))];
        let began = std::time::Instant::now();
        while self.made < vsb.len() + SHADERS.len() {
            if began.elapsed().as_millis() > 10 {
                return Ok(false);
            }
            unsafe {
                if let Some(b) = vsb.get(self.made) {
                    self.dev.CreateVertexShader(b, None, Some(&mut self.vs[self.made]))?;
                } else {
                    let mut p = None;
                    self.dev.CreatePixelShader(SHADERS[self.made - vsb.len()], None, Some(&mut p))?;
                    self.ps.push(p);
                }
                if self.made == 0 {
                    let e = |n, f, o| D3D11_INPUT_ELEMENT_DESC { SemanticName: n, SemanticIndex: 0, Format: f, InputSlot: 0, AlignedByteOffset: o, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, InstanceDataStepRate: 0 };
                    self.dev.CreateInputLayout(&[e(s!("P"), DXGI_FORMAT_R16G16B16A16_SINT, 0), e(s!("C"), DXGI_FORMAT_R8G8B8A8_SINT, 8), e(s!("T"), DXGI_FORMAT_R8G8B8A8_UINT, 12)], vsb[0], Some(&mut self.layout))?;
                }
            }
            self.made += 1;
        }
        Ok(true)
    }
    /// Everything that depends on the game's textures starts again.
    pub fn reload(&mut self) {
        (self.uploaded, self.there) = (0, None);
        self.isles.clear();
        self.textures.clear();
        self.beasts.clear();
        self.trophies.clear();
        self.clouds = None;
    }
    pub fn forget(&mut self, texture: &str) {
        self.textures.remove(texture);
    }
    /// Gives the large buffers back, while the game needs the memory more.
    pub fn sleep(&mut self) {
        self.reload();
        (self.targets, self.tile_tex, self.tile_srv) = (None, None, None);
        (self.number, self.curtain, self.room, self.freight) = (None, None, None, None);
        unsafe {
            self.ctx.ClearState();
            self.ctx.Flush();
            if let Ok(d) = self.dev.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }

    pub fn has_drawn(&self, name: &str) -> bool {
        self.drawn.contains_key(name)
    }
    /// A picture that lives only here, such as the skin being painted.
    pub fn put_image(&mut self, name: &str, i: &Image) {
        self.textures.remove(name);
        self.drawn.insert(name.into(), i.clone());
    }
    pub fn image(&self, name: &str) -> Option<Image> {
        if let Some(i) = self.drawn.get(name) {
            return Some(i.clone());
        }
        if name.contains("player") || Path::new(name).is_absolute() { tex::skin(&self.dir, name) } else { tex::load(&self.dir, name) }
    }
    /// Without the game's files the player stands there in plain clay.
    fn clay(name: &str) -> Image {
        if !name.contains("player") {
            return Image { w: 1, h: 1, px: vec![0; 4] };
        }
        let bare = |x: usize, y: usize| if y < 16 { x < 32 } else if y < 32 { true } else { y >= 48 && (16..48).contains(&x) };
        Image { w: 64, h: 64, px: (0..64 * 64).flat_map(|i| if bare(i % 64, i / 64) { [225, 228, 222, 255] } else { [0; 4] }).collect() }
    }
    fn texture(&mut self, name: &str) -> Srv {
        if let Some(t) = self.textures.get(name) {
            return t.clone();
        }
        let i = self.image(name).unwrap_or_else(|| Self::clay(name));
        let mut srv = None;
        unsafe {
            let mut t = None;
            let d = D3D11_TEXTURE2D_DESC { Width: i.w, Height: i.h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
            if self.dev.CreateTexture2D(&d, Some(&D3D11_SUBRESOURCE_DATA { pSysMem: i.px.as_ptr() as _, SysMemPitch: i.w * 4, ..Default::default() }), Some(&mut t)).is_ok() {
                let _ = self.dev.CreateShaderResourceView(t.as_ref().unwrap(), None, Some(&mut srv));
            }
        }
        self.textures.insert(name.into(), srv.clone());
        srv
    }
    fn upload_tiles(&mut self) {
        let all = self.tiles.names.len().min(LAYERS as usize);
        if self.tile_tex.as_ref().is_none_or(|t| (t.1 as usize) < all) {
            let n = (all as u32).next_multiple_of(32).min(LAYERS);
            let (mut t, mut srv) = (None, None);
            unsafe {
                let d = D3D11_TEXTURE2D_DESC { Width: 16, Height: 16, MipLevels: 5, ArraySize: n, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
                if self.dev.CreateTexture2D(&d, None, Some(&mut t)).is_err() {
                    return;
                }
                let _ = self.dev.CreateShaderResourceView(t.as_ref().unwrap(), None, Some(&mut srv));
            }
            (self.tile_tex, self.tile_srv, self.uploaded) = (t.map(|t| (t, n)), srv, 0);
        }
        let Some((tex, _)) = &self.tile_tex else { return };
        for l in self.uploaded..all {
            for (m, px) in tex::mips(&tex::tile(&self.dir, &self.tiles.names[l])).iter().enumerate() {
                unsafe { self.ctx.UpdateSubresource(tex, m as u32 + l as u32 * 5, None, px.as_ptr() as _, 64 >> m, 0) };
            }
        }
        self.uploaded = all;
    }
    fn isle(&mut self, biome: &str) -> Result<()> {
        if !self.isles.contains_key(biome) {
            let i = island(biome, &mut self.tiles);
            self.isles.insert(biome.into(), Isle { land: upload(&self.dev, &i.land)?, water: upload(&self.dev, &i.water)?, falls: upload(&self.dev, &i.falls)?, herd: Herd::new(biome, i.ground, None), prizes: Prizes::default(), tops: i.tops });
        }
        self.upload_tiles();
        Ok(())
    }
    pub fn set_custom_island(&mut self, key: &str, biome: &str, edits: &[IslandEdit], replace: bool, spawn: Option<[i32; 3]>) -> Result<()> {
        // Its animals follow the biome it was built on, whatever the instance says now.
        self.stable(biome);
        let i = island_with_edits(biome, edits, replace, &mut self.tiles);
        self.isles.insert(key.into(), Isle { land: upload(&self.dev, &i.land)?, water: upload(&self.dev, &i.water)?, falls: upload(&self.dev, &i.falls)?, herd: Herd::new(biome, i.ground, spawn), prizes: Prizes::default(), tops: i.tops });
        self.upload_tiles();
        Ok(())
    }
    fn fit(&mut self, size: (u32, u32)) -> Result<()> {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return Ok(());
        }
        (self.targets, self.stale) = (None, false);
        let make = |f, count, bind: D3D11_BIND_FLAG| -> Result<ID3D11Texture2D> {
            let mut t = None;
            unsafe { self.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: size.0, Height: size.1.div_ceil(STRIPS), MipLevels: 1, ArraySize: 1, Format: f, SampleDesc: DXGI_SAMPLE_DESC { Count: count, Quality: 0 }, BindFlags: bind.0 as u32, ..Default::default() }, None, Some(&mut t))? };
            made(t)
        };
        let colour = make(DXGI_FORMAT_B8G8R8A8_UNORM, self.samples, D3D11_BIND_RENDER_TARGET)?;
        let strip = make(DXGI_FORMAT_B8G8R8A8_UNORM, 1, D3D11_BIND_RENDER_TARGET)?;
        let depth = make(DXGI_FORMAT_D16_UNORM, self.samples, D3D11_BIND_DEPTH_STENCIL)?;
        let (mut rtv, mut dsv) = (None, None);
        let shadow = unsafe {
            self.dev.CreateRenderTargetView(&colour, None, Some(&mut rtv))?;
            self.dev.CreateDepthStencilView(&depth, None, Some(&mut dsv))?;
            let mut t = None;
            self.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: SHADOW, Height: SHADOW, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R16_TYPELESS, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_DEPTH_STENCIL.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() }, None, Some(&mut t))?;
            let t = made(t)?;
            let mut shadow = (None, None);
            self.dev.CreateDepthStencilView(&t, Some(&D3D11_DEPTH_STENCIL_VIEW_DESC { Format: DXGI_FORMAT_D16_UNORM, ViewDimension: D3D11_DSV_DIMENSION_TEXTURE2D, ..Default::default() }), Some(&mut shadow.0))?;
            self.dev.CreateShaderResourceView(&t, Some(&D3D11_SHADER_RESOURCE_VIEW_DESC { Format: DXGI_FORMAT_R16_UNORM, ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D, Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } } }), Some(&mut shadow.1))?;
            shadow
        };
        self.targets = Some(Targets { colour, strip, shadow, rtv, dsv, size });
        Ok(())
    }

    /// Smooths the edges of one strip and puts it in its place.
    fn smooth(&self, to: &ID3D11Texture2D, n: u32, size: (u32, u32)) {
        let (Some(t), high) = (&self.targets, size.1.div_ceil(STRIPS)) else { return };
        let part = D3D11_BOX { right: size.0, bottom: high.min(size.1.saturating_sub(n * high)), back: 1, ..Default::default() };
        unsafe {
            self.ctx.ResolveSubresource(&t.strip, 0, &t.colour, 0, DXGI_FORMAT_B8G8R8A8_UNORM);
            if part.bottom > 0 {
                self.ctx.CopySubresourceRegion(to, 0, 0, n * high, 0, &t.strip, 0, Some(&part));
            }
        }
    }

    fn put<T>(&self, b: &Option<ID3D11Buffer>, v: &T) {
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            if self.ctx.Map(b.as_ref().unwrap(), 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                (m.pData as *mut T).copy_from_nonoverlapping(v, 1);
                self.ctx.Unmap(b.as_ref().unwrap(), 0);
            }
        }
    }
    fn draw(&self, b: &Buf, o: &Obj) {
        self.put(&self.obj, o);
        unsafe {
            self.ctx.IASetVertexBuffers(0, 1, Some(&Some(b.0.clone())), Some(&(size_of::<Vertex>() as u32)), Some(&0));
            for from in (0..b.1 / 4).step_by(QUADS as usize) {
                self.ctx.DrawIndexed((b.1 / 4 - from).min(QUADS) * 6, 0, (from * 4) as i32);
            }
        }
    }
    /// Small cubes, many at a time. Leaves the usual vertex shader in place.
    fn scatter(&self, all: &[party::Bit]) {
        unsafe {
            self.ctx.VSSetShader(self.vs[3].as_ref(), None);
            self.ctx.VSSetConstantBuffers(2, Some(&[self.bits.clone()]));
            self.with(Ps::Bits);
            self.ctx.IASetVertexBuffers(0, 1, Some(&Some(self.block.0.clone())), Some(&(size_of::<Vertex>() as u32)), Some(&0));
            for some in all.chunks(BITS) {
                let mut full = [[[0.0; 4]; 5]; BITS];
                for (to, (world, tint)) in full.iter_mut().zip(some) {
                    to[..4].copy_from_slice(&world.0);
                    to[4] = *tint;
                }
                self.put(&self.bits, &full);
                self.ctx.DrawIndexedInstanced(self.block.1 / 4 * 6, some.len() as u32, 0, 0, 0);
            }
            self.ctx.VSSetShader(self.vs[0].as_ref(), None);
        }
    }
    fn with(&self, p: Ps) {
        unsafe { self.ctx.PSSetShader(self.ps[p as usize].as_ref(), None) }
    }
    fn bind(&self, slot: u32, t: Srv) {
        unsafe { self.ctx.PSSetShaderResources(slot, Some(&[t])) }
    }
    fn state(&self, depth: &Option<ID3D11DepthStencilState>, blend: Option<usize>) {
        unsafe {
            self.ctx.OMSetDepthStencilState(depth.as_ref(), 0);
            match blend {
                Some(i) => self.ctx.OMSetBlendState(self.blend[i].as_ref(), None, u32::MAX),
                None => self.ctx.OMSetBlendState(None::<&ID3D11BlendState>, None, u32::MAX),
            }
        }
    }

    fn draw_land(&self, s: &Scene, rings: &[(&str, [f32; 4])], plain: &Obj) {
        if let Some([room, cloth]) = self.room.as_ref().filter(|_| s.room() > 0.0) {
            // It is made around the block at the middle, like an island.
            self.draw(room, &Obj { world: shift([s.spawn[0] - 0.5, s.spawn[1], s.spawn[2] - 0.5]), ring: [s.room_ring(), -10.0, 1.0, 0.0], ..*plain });
            for world in s.folds() {
                self.draw(cloth, &Obj { world, ..*plain });
            }
        }
        for (b, ring) in rings.iter().filter(|r| r.1[0] > 0.0) {
            if let Some(l) = &self.isles[*b].land {
                self.draw(l, &Obj { ring: *ring, ..*plain });
            }
        }
    }
    fn draw_freight(&self, s: &Scene, plain: &Obj) {
        if let Some(([track, ..], goods)) = &self.freight {
            for world in s.rails() {
                self.draw(track, &Obj { world, ..*plain });
            }
            for (kind, world) in s.goods() {
                self.draw(&goods[kind], &Obj { world, ..*plain });
            }
        }
    }
    fn draw_cart(&self, s: &Scene, plain: &Obj) {
        if let Some((([_, wall, floor], _), parts)) = self.freight.as_ref().zip(s.cart()) {
            for (i, world) in parts.into_iter().enumerate() {
                self.draw(if i < 4 { wall } else { floor }, &Obj { world, ..*plain });
            }
        }
    }
    /// Where this frame's trophies are. They are placed once, and the animals then walk around them.
    fn shelve(&mut self, s: &Scene) -> Vec<(usize, M4)> {
        let there = match self.there { Some(t) => t, None => *self.there.insert(self.image("block/dirt").is_some()) };
        let shown = !s.wardrobe() && !s.island_edit && s.act != Act::Inside && there;
        let Some(isle) = self.isles.get_mut(&s.biome).filter(|_| shown) else { return vec![] };
        if isle.prizes.mask != s.trophies {
            let spots = trophies::place(s.trophies, isle.herd.ground(), isle.herd.player(), &isle.herd.standing());
            isle.herd.taken = spots.iter().map(|(_, p)| [p[0], p[2]]).collect();
            isle.prizes = Prizes { mask: s.trophies, spots };
        }
        let spots = isle.prizes.spots.clone();
        for &(n, _) in &spots {
            if !self.trophies.contains_key(&n) {
                if let Ok(Some(b)) = upload(&self.dev, &trophies::mesh(n, &mut self.tiles)) {
                    self.trophies.insert(n, b);
                }
                self.upload_tiles();
            }
        }
        spots.into_iter().map(|(n, p)| {
            // They come and go with the ring that moves the ground under them.
            let far = (p[0] as f32).hypot(p[2] as f32) + p[1].max(0) as f32 * 0.5 + 3.0;
            let k = ((s.now_ring[0] - far) / 4.5).clamp(0.0, 1.0) * (1.0 - ((s.now_ring[1] - far + 3.0) / 3.0).clamp(0.0, 1.0));
            (n, scale(k, k, k) * shift([p[0] as f32 + 0.5, p[1] as f32, p[2] as f32 + 0.5]))
        }).collect()
    }
    /// Where each trophy shown on this island is, for the pointer.
    pub fn trophy_spots(&self, biome: &str) -> &[(usize, [i32; 3])] {
        self.isles.get(biome).map_or(&[], |i| &i.prizes.spots)
    }
    /// The meshes and pictures of this island's animals. Without the game's files there are none.
    fn stable(&mut self, biome: &str) {
        for a in life::animals(biome) {
            if !self.beasts.contains_key(a.skin) {
                let there = std::iter::once(a.skin).chain(a.wool).all(|t| self.image(t).is_some());
                let parts = a.meshes().iter().map(|(m, over)| upload(&self.dev, m).ok().flatten().filter(|_| there).map(|b| (b, *over))).collect();
                self.beasts.insert(a.skin, parts);
                std::iter::once(a.skin).chain(a.wool).for_each(|t| { self.texture(t); });
            }
        }
    }

    /// The first free height of every column of an island drawn before.
    pub fn tops(&self, biome: &str) -> Vec<i8> {
        self.isles.get(biome).map_or(vec![], |i| i.tops.clone())
    }

    /// Draws the scene again, large, in strips so that no big texture is ever held, and hands out their RGB rows from the top.
    /// `share` is how much of the window's view the picture keeps, by height.
    pub fn photo(&mut self, s: &mut Scene, skin: &str, cape: Option<&str>, [w, h]: [u32; 2], share: f32, mut rows: impl FnMut(Vec<u8>)) -> Result<()> {
        const STRIP: u32 = 135;
        let samples = std::mem::replace(&mut self.samples, 4);
        let done = (|| -> Result<()> {
            let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: STRIP, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32, ..Default::default() };
            let (mut strip, mut read) = (None, None);
            unsafe {
                self.dev.CreateTexture2D(&desc, None, Some(&mut strip))?;
                self.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..desc }, None, Some(&mut read))?;
            }
            let (strip, read) = (made(strip)?, made(read)?);
            let tall = HALF_TAN * share;
            let wide = tall * w as f32 / h as f32;
            for top in (0..h).step_by(STRIP as usize) {
                let centre = tall - (top as f32 + STRIP as f32 / 2.0) / h as f32 * 2.0 * tall;
                s.crop = Some([wide, tall * STRIP as f32 / h as f32, 0.0, centre]);
                self.render(s, skin, cape, (w, STRIP), &strip)?;
                let keep = STRIP.min(h - top);
                let mut px = Vec::with_capacity((w * keep * 3) as usize);
                unsafe {
                    self.ctx.CopyResource(&read, &strip);
                    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                    self.ctx.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                    for y in 0..keep {
                        let row = std::slice::from_raw_parts((m.pData as *const u8).add((y * m.RowPitch) as usize), w as usize * 4);
                        px.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
                    }
                    self.ctx.Unmap(&read, 0);
                }
                rows(px);
            }
            Ok(())
        })();
        s.crop = None;
        self.samples = samples;
        self.targets = None;
        unsafe { self.ctx.Flush() };
        done
    }

    pub fn render(&mut self, s: &Scene, skin: &str, cape: Option<&str>, size: (u32, u32), to: &ID3D11Texture2D) -> Result<()> {
        while !self.warm()? {}
        self.fit(size)?;
        self.steps += 1;
        // A dressed island that is no longer seen goes, so that a season doesn't stay in memory twice.
        self.isles.retain(|k, _| !k.contains('~') || *k == s.biome || s.old.as_deref() == Some(k));
        self.isle(&s.biome)?;
        if let Some(o) = &s.old {
            self.isle(o)?;
        }
        if s.wardrobe() && self.room.is_none() {
            let (room, wool) = (room(&mut self.tiles), self.tiles.id("red_wool"));
            self.room = upload(&self.dev, &room)?.zip(upload(&self.dev, &Mesh::cloth(wool))?).map(|(a, b)| [a, b]);
            self.upload_tiles();
        }
        if s.loading.is_some() && self.freight.is_none() {
            let [deck, rail] = ["spruce_planks", "rail"].map(|t| self.tiles.id(t));
            let [wall, floor] = Mesh::cart();
            let goods: Vec<Mesh> = GOODS.iter().map(|g| Mesh::block(self.tiles.id(g))).collect();
            let up = |m: &Mesh| upload(&self.dev, m).ok().flatten();
            self.freight = (|| Some(([up(&Mesh::track(deck, rail))?, up(&wall)?, up(&floor)?], goods.iter().map(up).collect::<Option<Vec<_>>>()?)))();
            self.upload_tiles();
        }
        let cart_skin = s.cart().map(|_| self.texture("entity/minecart/minecart"));
        if self.clouds.is_none() {
            let map = self.image("environment/clouds");
            self.clouds = upload(&self.dev, &Mesh::clouds(|x, z| map.as_ref().is_some_and(|m| m.px[((z as u32 % m.h * m.w + x as u32 % m.w) * 4 + 3) as usize] > 10)))?;
        }
        self.stable(&s.biome_style);
        if let Some(o) = &s.old {
            self.stable(o);
        }
        let wet = s.falling.1 > 0.0;
        if wet && self.curtain.is_none() {
            self.curtain = upload(&self.dev, &life::curtain())?;
        }
        let drops = if !wet { vec![] } else { match s.falling.0 { Fall::Rain => &["environment/rain"][..], Fall::Snow => &["environment/snow"], Fall::Petals => &life::PETALS }.iter().map(|t| self.texture(t)).collect() };
        let skin = self.texture(skin);
        let cape_srv = cape.filter(|c| self.drawn.contains_key(*c)).map(|c| self.texture(c));
        let [still, flow, portal, flint] = ["block/water_still", "block/water_flow", "block/nether_portal", "item/flint_and_steel"].map(|n| self.texture(n));
        let (day, dusk, night) = (s.day(), s.dusk(), s.day() < 0.5);
        let celestial = self.texture(if night { "environment/celestial/moon/full_moon" } else { "environment/celestial/sun" });

        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let cam_rot = turn(s.eye_turn[0], s.eye_turn[1], 0.0);
        let view = shift(s.eye.map(|v| -v)) * transpose(cam_rot);
        // The dressing room has its own light, from the front, whatever the hour.
        let room = s.room();
        let sun_rot = turn(-46.0 + room * 8.0, -58.0 + room * 36.0, 0.0);
        let sun_dir = [sun_rot.0[2][0], sun_rot.0[2][1], sun_rot.0[2][2]]; // towards the light
        // In the wardrobe the shadow map covers just the room, so the shadows stay crisp.
        let (half, focus) = if room > 0.0 { (6.0, [s.spawn[0], s.spawn[1] + 1.5, s.spawn[2] - 0.5]) } else { (25.0, [0.0, 0.0, 0.0]) };
        let mut sun_view = shift([-focus[0], -focus[1], -focus[2]]) * transpose(sun_rot) * shift([0.0, 0.0, -60.0]);
        // Whole-texel steps, so shadows never crawl.
        for k in 0..2 {
            let step = half * 2.0 / SHADOW as f32;
            sun_view.0[3][k] = (sun_view.0[3][k] / step).round() * step;
        }
        let sun_vp = sun_view * ortho(half, 1.0, 120.0);
        let four = |c: V3, a: f32| [c[0], c[1], c[2], a];
        // Rain takes some of the sun and greys the sky.
        let gloom = if s.falling.0 == Fall::Rain { s.falling.1 * 0.5 } else { 0.0 };
        let dull = |c: V3| mix(c, [(c[0] + c[1] + c[2]) / 3.0 * 0.86; 3], gloom);
        let deep = s.biome_style == "deep";
        let (la, lb) = if deep { ([-6.5, 3.0, 2.5], [7.5, 3.0, 1.5]) } else { ([-4.5, 1.9, 1.5], [4.5, 2.1, -3.5]) };
        let glow = if deep { [0.12, 0.76, 0.80] } else { [1.0, 0.46, 0.13] };
        let (la, lb) = if room > 0.0 { let [x, y, z] = s.spawn; ([x - 2.0, y + 1.3, z - 2.6], [x + 2.0, y + 1.3, z - 2.6]) } else { (la, lb) };
        let glow = mix(glow, [1.0, 0.52, 0.2], if room > 0.0 { 1.0 } else { 0.0 });
        let dark = if room > 0.0 { room * 0.5 } else { 1.0 - day };
        let lamp = |x: f32| four(glow.map(|c| c * dark * (2.3 + 0.16 * (s.clock * 7.0 + x).sin())), 0.0);
        let [hx, hy, cx, cy] = s.crop.unwrap_or([HALF_TAN * aspect, HALF_TAN, 0.0, 0.0]);
        let mut lens = perspective(hy, hx / hy, s.near(), 1200.0);
        (lens.0[2][0], lens.0[2][1]) = (cx / hx, cy / hy);
        // The sky is traced through the same part of the view, by leaning its rays.
        let mut lean = shift([0.0; 3]);
        (lean.0[2][0], lean.0[2][1]) = (-cx, -cy);
        let f = Frame {
            vp: view * lens,
            sun_vp, cam_rot: lean * cam_rot,
            cam: four(s.eye, s.clock),
            sun_dir: four(sun_dir, s.painted),
            sun: four(mix(mix([0.42, 0.52, 0.86], mix([1.0, 0.96, 0.88], [1.0, 0.68, 0.42], dusk), day).map(|c| c * (0.5 + day * 0.72) * (1.0 - gloom * 0.7)), [1.0, 0.95, 0.87], room), 0.0),
            ambient: four(mix(mix([0.21, 0.25, 0.42], [0.45, 0.49, 0.57], day), [0.46, 0.45, 0.47], room), 0.0),
            shade: four(mix(mix([0.16, 0.18, 0.34], [0.34, 0.33, 0.44], day), [0.4, 0.36, 0.36], room), 0.0),
            lamp_at: [four(la, 0.0), four(lb, 0.0), [1.0, 1.6, -2.6, 0.0]],
            lamp: [lamp(la[0]), lamp(lb[0]), four([0.42, 0.1, 1.0].map(|c| c * s.lit * 1.7), 0.0)],
            high: four(dull(mix([0.03, 0.045, 0.13], [0.46, 0.67, 0.98], day)), 1.0),
            low: four(dull(mix([0.11, 0.14, 0.30], [0.80, 0.89, 0.99], day)), 1.0),
            warm: [1.0, 0.66, 0.47, dusk * 0.85],
            lens: [hx, hy, (1.0 - day * 1.6).max(0.0), 1.0 / SHADOW as f32],
        };
        self.put(&self.frame, &f);
        const TILE: [f32; 4] = [1.0 / 16.0, 1.0 / 16.0, 0.0, 0.0];
        const SKIN: [f32; 4] = [1.0 / 64.0, 1.0 / 64.0, 0.0, 0.0];
        const CAPE: [f32; 4] = [1.0 / 64.0, 1.0 / 32.0, 0.0, 0.0];
        let one = shift([0.0; 3]);
        let plain = Obj { world: one, tint: [1.0; 4], ring: [0.0; 4], uv: TILE };
        // A black, empty shape cannot be told apart from a hole, so faded-out layers are skipped, not drawn.
        let rings: Vec<(&str, [f32; 4])> = std::iter::once((s.biome.as_str(), [s.now_ring[0], s.now_ring[1], 1.0, 0.0])).chain(s.old.as_deref().map(|o| (o, [s.old_ring[0], s.old_ring[1], 1.0, 0.0]))).collect();
        let limbs = if s.slim { 12 } else { 0 };
        let blocks: Vec<M4> = s.portal_blocks().collect();
        let prizes = self.shelve(s);
        let mut beasts = vec![];
        if s.animals && !s.wardrobe() && !s.island_edit && s.act != Act::Inside {
            for (b, ring) in &rings {
                if let Some(i) = self.isles.get_mut(*b) {
                    i.herd.step(s.clock - self.clock);
                    beasts.extend(i.herd.parts(*ring));
                }
            }
        }
        self.clock = s.clock;
        // The New Year look. Nothing of it is part of an island, so the player's own stays as it is.
        let (mut bits, mut sparks) = (vec![], vec![]);
        let party = s.party.filter(|_| !s.wardrobe() && !s.island_edit && s.act != Act::Inside);
        let glowing = if let Some((look, show)) = party {
            if self.number.is_none() {
                self.number = upload(&self.dev, &party::number())?;
            }
            bits = party::lanterns(look, s.clock);
            if s.player_visible {
                bits.extend(party::hat(look, 8.0, shift([0.0, 8.0, 0.0]) * s.limbs[0]));
            }
            for (kind, n, world) in &beasts {
                if let Some((at, wide)) = kind.crown(*n) {
                    bits.extend(party::hat(look, wide, shift(at) * *world));
                }
            }
            if s.motion {
                sparks = party::fireworks(look, s.clock, show);
                if (0.0..5.0).contains(&s.confetti) {
                    bits.extend(party::confetti(look, s.confetti, PORTAL));
                }
            }
            Some(self.texture(if look == party::Look::Gold { "block/glowstone" } else { "block/redstone_lamp_on" }))
        } else {
            None
        };

        unsafe {
            let c = &self.ctx;
            c.IASetInputLayout(self.layout.as_ref());
            c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.IASetIndexBuffer(self.quads.as_ref(), DXGI_FORMAT_R16_UINT, 0);
            let cb = [self.frame.clone(), self.obj.clone()];
            c.VSSetConstantBuffers(0, Some(&cb));
            c.PSSetConstantBuffers(0, Some(&cb));
            c.PSSetSamplers(0, Some(&self.samplers));
            let port = |w: u32, h: u32| c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));

            let t = self.targets.as_ref().unwrap();
            /* shadows */
            self.bind(0, self.tile_srv.clone());
            self.stale = s.calm() && !self.stale;
            if !self.stale {
                self.bind(2, None);
                c.OMSetRenderTargets(None, t.shadow.0.as_ref());
                c.ClearDepthStencilView(t.shadow.0.as_ref().unwrap(), D3D11_CLEAR_DEPTH.0, 1.0, 0);
                port(SHADOW, SHADOW);
                c.RSSetState(self.slanted.as_ref());
                c.VSSetShader(self.vs[1].as_ref(), None);
                self.state(&self.write, None);
                self.with(Ps::Shadow);
                self.draw_land(s, &rings, &plain);
                c.PSSetShader(None::<&ID3D11PixelShader>, None);
                for (kind, n, world) in &beasts {
                    if let Some((b, _)) = &self.beasts[kind.skin][*n] {
                        self.draw(b, &Obj { world: *world, ..plain });
                    }
                }
                for m in &blocks {
                    self.draw(&self.block, &Obj { world: *m, ..plain });
                }
                for (n, world) in &prizes {
                    if let Some(b) = self.trophies.get(n) {
                        self.draw(b, &Obj { world: *world, ..plain });
                    }
                }
                self.draw_freight(s, &plain);
                self.draw_cart(s, &plain);
                if s.player_visible {
                    for i in 0..6 {
                        self.draw(&self.limbs[limbs + i], &Obj { world: s.limbs[i], ..plain });
                    }
                    if cape_srv.is_some() {
                        self.draw(&self.cape, &Obj { world: s.cape, ..plain });
                    }
                }
            }

            let high = size.1.div_ceil(STRIPS);
            for n in 0..STRIPS {
                // Small things are only drawn in the strips they can reach.
                let (from, till) = (1.0 - 2.0 * (n * high) as f32 / size.1 as f32, 1.0 - 2.0 * ((n + 1) * high) as f32 / size.1 as f32);
                let seen = |world: &M4| {
                    let at = |c: usize| (0..4).map(|k| world.0[3][k] * f.vp.0[k][c]).sum::<f32>();
                    let (y, w) = (at(1), at(3));
                    let reach = 3.0 / hy;
                    w < 3.0 || (y - reach) / w < from && (y + reach) / w > till
                };
                /* sky */
                c.OMSetRenderTargets(Some(&[t.rtv.clone()]), t.dsv.as_ref());
                c.ClearDepthStencilView(t.dsv.as_ref().unwrap(), D3D11_CLEAR_DEPTH.0, 1.0, 0);
                c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftY: -((n * high) as f32), Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
                c.RSSetState(self.solid.as_ref());
                self.bind(2, t.shadow.1.clone());
                c.VSSetShader(self.vs[2].as_ref(), None);
                self.with(Ps::Sky);
                self.state(&self.none, None);
                c.Draw(3, 0);
                c.VSSetShader(self.vs[0].as_ref(), None);
                self.state(&self.none, Some(2));
                self.with(Ps::Card);
                self.bind(1, celestial.clone());
                let at = [s.eye[0] + if night { 215.0 } else { 150.0 }, s.eye[1] - if night { 83.0 } else { 70.0 }, s.eye[2] - 890.0];
                // The number has the moon's place.
                if party.is_none() {
                    self.draw(&self.card, &Obj { world: scale(170.0, 170.0, 1.0) * cam_rot * shift(at), tint: four([1.0 - gloom * 1.8; 3], 1.0), uv: [1.0, 1.0, 0.0, 0.0], ..plain });
                }

                /* land, player, portal frame */
                if self.steps < 2 {
                    self.smooth(to, n, size);
                    continue;
                }
                self.state(&self.write, Some(0));
                self.with(Ps::Block);
                self.draw_land(s, &rings, &plain);
                for m in blocks.iter().filter(|m| seen(m)) {
                    self.draw(&self.block, &Obj { world: *m, ..plain });
                }
                for (n, world) in prizes.iter().filter(|p| seen(&p.1)) {
                    if let Some(b) = self.trophies.get(n) {
                        self.draw(b, &Obj { world: *world, ..plain });
                    }
                }
                self.draw_freight(s, &plain);
                self.with(Ps::Skin);
                self.state(&self.write, None);
                if let Some(t) = &cart_skin {
                    self.bind(1, t.clone());
                    self.draw_cart(s, &Obj { uv: [1.0 / 64.0, 1.0 / 32.0, 0.0, 0.0], ..plain });
                }
                for (kind, n, world) in beasts.iter().filter(|b| seen(&b.2)) {
                    if let Some((b, wool)) = &self.beasts[kind.skin][*n] {
                        self.bind(1, self.textures[if *wool { kind.wool.unwrap_or(kind.skin) } else { kind.skin }].clone());
                        self.draw(b, &Obj { world: *world, uv: [1.0 / kind.sheet[0], 1.0 / kind.sheet[1], 0.0, 0.0], ..plain });
                    }
                }
                if s.player_visible {
                    self.with(Ps::Skin);
                    self.state(&self.write, None);
                    self.bind(1, skin.clone());
                    for i in (0..12).filter(|i| seen(&s.limbs[i % 6])) {
                        self.draw(&self.limbs[limbs + i], &Obj { world: s.limbs[i % 6], uv: SKIN, ..plain });
                    }
                    if let Some(cape) = &cape_srv {
                        self.bind(1, cape.clone());
                        self.draw(&self.cape, &Obj { world: s.cape, uv: CAPE, ..plain });
                    }
                    if let Some(m) = s.tool {
                        self.bind(1, flint.clone());
                        self.draw(&self.card, &Obj { world: m, uv: [1.0, 1.0, 0.0, 0.0], ..plain });
                    }
                }

                if let (Some(t), Some(m)) = (&glowing, &self.number) {
                    self.state(&self.write, None);
                    self.with(Ps::Card);
                    self.bind(1, t.clone());
                    let float = (s.clock * 0.5).sin() * 0.4;
                    if s.photo.is_some() || s.number && s.page == Page::Home {
                        self.draw(m, &Obj { world: turn(0.0, NUMBER.1, 0.0) * shift([NUMBER.0[0], NUMBER.0[1] + float, NUMBER.0[2]]), ..plain });
                    }
                    self.scatter(&bits);
                }

                /* see-through things, far to near */
                if self.steps < 3 {
                    self.smooth(to, n, size);
                    continue;
                }
                self.state(&self.read, Some(1));
                if let Some(cl) = &self.clouds {
                    // Written to depth, so the back faces of a cloud never show through its front.
                    self.state(&self.write, Some(1));
                    self.with(Ps::Cloud);
                    let tint = four(mix([0.045, 0.06, 0.13], mix([1.0, 1.0, 1.0], [1.0, 0.62, 0.5], dusk), day), 0.82);
                    for (y, k) in [(-84.0, 0.9), (30.0, 0.8f32)] {
                        self.draw(cl, &Obj { world: scale(12.0 * k, 4.0, 12.0 * k) * shift([-40.0 + (s.clock * k) % 120.0, y, -330.0]), tint, ..plain });
                    }
                    self.state(&self.read, Some(1));
                }
                self.scatter(&sparks);
                self.with(Ps::Water);
                if !s.wardrobe() {
                    for (b, ring) in &rings {
                        let i = &self.isles[*b];
                        let tint = four(water_colour(if *b == s.biome.as_str() { &s.biome_style } else { b }), 0.8);
                        self.bind(1, still.clone());
                        if let Some(m) = &i.water {
                            self.draw(m, &Obj { ring: *ring, tint, uv: [1.0 / 16.0, 1.0 / 16.0, 10.0, 0.0], ..plain });
                        }
                        self.bind(1, flow.clone());
                        if let Some(m) = &i.falls {
                            self.draw(m, &Obj { ring: *ring, tint, uv: [0.5 / 16.0, 1.0 / 16.0, 20.0, 0.0], ..plain });
                        }
                    }
                }
                if wet {
                    self.with(Ps::Card);
                    let (fall, much) = s.falling;
                    let light = mix([0.42, 0.46, 0.62], [1.0, 1.0, 1.0], day);
                    if fall == Fall::Petals {
                        for (n, world, a) in life::petals(s.clock).into_iter().filter(|p| seen(&p.1)) {
                            self.bind(1, drops[n].clone());
                            self.draw(&self.card, &Obj { world, tint: four(light, a * much), uv: [1.0, 1.0, 0.0, 0.0], ..plain });
                        }
                    } else if let Some(m) = &self.curtain {
                        self.bind(1, drops[0].clone());
                        for world in life::curtains(fall, s.clock, s.eye_turn[1]) {
                            self.draw(m, &Obj { world, tint: four(light, much * if fall == Fall::Rain { 0.55 } else { 0.9 }), uv: [1.0, 1.0, 0.0, 0.0], ..plain });
                        }
                    }
                }
                if s.lit > 0.01 {
                    self.with(Ps::Portal);
                    self.bind(1, portal.clone());
                    self.draw(&self.card, &Obj { world: scale(2.0, 3.0, 1.0) * shift([PORTAL[0], PORTAL[1] + 1.5, PORTAL[2]]), ring: [0.0, 0.0, 0.0, s.glow], uv: [1.0, 1.0, 20.0, s.lit], ..plain });
                }
                self.smooth(to, n, size);
            }
            c.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
}

fn upload(dev: &ID3D11Device, m: &Mesh) -> Result<Option<Buf>> {
    if m.v.is_empty() {
        return Ok(None);
    }
    let mut b = None;
    // Not IMMUTABLE: Intel's driver reserves 2 MB for each of the first few.
    unsafe { dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of_val(&m.v[..]) as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32, ..Default::default() }, Some(&D3D11_SUBRESOURCE_DATA { pSysMem: m.v.as_ptr() as _, ..Default::default() }), Some(&mut b))? };
    Ok(b.map(|b| Buf(b, m.v.len() as u32)))
}
