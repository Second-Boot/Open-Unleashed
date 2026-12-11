//! Uniform-grid triangle soup for ground-height and ray queries.

use crate::quadtree::Entry;
use glam::Vec3;

/// `[0x5B3E0C]` = `0x3F7FF972` (0.99990): the triangle patch normal's `y` ceiling, 0x485F90 (0x486010 compare,
/// 0x486020 store of the same bits).
const TRI_NORMAL_Y_CAP: f32 = f32::from_bits(0x3F7F_F972);

/// `Tracker::overhead` 0x473330's starting best height: the immediate `0x7E967699` (1e38) stored at 0x473344.
const OVERHEAD_NONE: f32 = f32::from_bits(0x7E96_7699);

/// `[0x5B38EC]` = 3.5: the height above the point a patch must exceed to count as overhead (0x4733B8).
const OVERHEAD_CLEARANCE: f32 = 3.5;

/// Which patch ctor the original builds a `pr` primitive's shapes with (`RE/notes/
/// suspension-collision.md` §1.2, `RE/STRUCTURES.md` §2): quad `0x4853C0` (4 vertex pointers —
/// **one quad, two triangles, is one tree entry**) or triangle `0x485C50` (3 vertex pointers, one
/// triangle is one entry). The quadtree's split threshold (`RE/RENDERING.md` "What the tree
/// holds", `crate::quadtree::SPLIT_THRESHOLD`) counts entries of this kind, not triangles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchKind {
    Quad,
    Triangle,
}

/// Where a collision [`Triangle`] came from in the original's own terms — which `.crp` article
/// and which `pr` primitive within it (`nfs_assets::mesh::MaterialMesh::prim_index`) built it, and
/// by which patch ctor ([`PatchKind`]). Set by `nfs_assets::track::TrackGeometry::collision_grid`;
/// `None` on a triangle built by [`Triangle::new`] (test/scenario grids with no such origin).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchSource {
    pub article: usize,
    pub primitive: usize,
    pub kind: PatchKind,
}

#[derive(Debug, Clone, Copy)]
pub struct Triangle {
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    /// Caller-defined surface id (e.g. material index) returned by queries.
    pub surface: u32,
    /// The three vertex colours, 0..255 per channel. The original interpolates the ground patch's
    /// vertex colours at the car's position to light the car (0x474700, `lighting.md`); a hit
    /// returns the same value interpolated over the triangle.
    pub colors: [[u8; 4]; 3],
    /// The original patch this triangle is (half of, for a quad) — see [`PatchSource`] and
    /// [`TriangleGrid::patches`]. `None` for a triangle with no known origin.
    pub source: Option<PatchSource>,
}

impl Triangle {
    /// A triangle with white vertices (for callers that have no colours) and no known patch
    /// origin.
    pub fn new(a: Vec3, b: Vec3, c: Vec3, surface: u32) -> Self {
        Self { a, b, c, surface, colors: [[255; 4]; 3], source: None }
    }

    /// The patch's `contains(pt)` (vtable +0xC): the point's plan inside the triangle's, edges
    /// included — the test [`TriangleGrid::patches_at`] makes.
    pub fn contains_xz(&self, p: Vec3) -> bool {
        let side = |a: Vec3, b: Vec3| (b.x - a.x) * (p.z - a.z) - (b.z - a.z) * (p.x - a.x);
        let (d0, d1, d2) = (side(self.a, self.b), side(self.b, self.c), side(self.c, self.a));
        (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0)
    }
}

/// A body's own ground tracker `car+8` (`suspension-collision.md` §1.1) with the plane
/// `car+0x3E8` / `car+0x400` that 0x499520 keeps from it — read 2026-09-25, CONFIRMED unless a
/// line says otherwise.
///
/// * [`Self::update_zone`] is `Tracker::updateZone(pos, keep = 1)` 0x474060: a cached patch that
///   still contains the point is kept and `changed` (`+9`) cleared; otherwise `findPatch`
///   0x473240 — the drivable patch (`word & 0xF`) under the point whose centre height is nearest `p.y`
///   ([`TriangleGrid::patches_at`]) — with `changed = (patch != old)`, the zone word `+0x24`
///   the patch's or 0. The normal `+0xC` (0x474420 → 0x474320) is the patch's; with no patch it
///   keeps the last one's.
/// * [`Self::refresh_plane`] is 0x499520: the plane point `car+0x400` becomes the **patch centre**
///   `¼·Σ point(i), i = 0…3` (0x49953C…0x4995F2) — for a triangle `point(3)` is `point(0)`
///   (0x486030's `i mod 3`), so `(2a + b + c)/4`; a zero result (no patch: `Tracker::point`
///   0x4745F0 answers the zero vector) restores the old one and returns (0x4995F8…0x499642);
///   else, when the zone changed, the plane normal `car+0x3E8` becomes the tracker's
///   (0x499643…0x49966D). The tangent `+0x3F4`, `+0x3DC` and the slice vectors `+0x3B8…` it also
///   writes have no reader in this port.
///
/// The car runs both from **0x49AF70** (`+0xE0C`, 32 Hz, priority 6 — before `Car_simulate` and
/// `Car_ground` at 0x1E; gated on `+0x7F`, `!+0x7D`, `+0x7C`), `Susp_AI` 0x4998C0 runs
/// `updateZone` again without the refresh, and a smackable's setup 0x4A1510 runs 0x4994F0
/// (`update` + `updateZone`) and then 0x499520.
///
/// MEDIUM: the port's patches are the primitives' triangles, so a quad of the original is two
/// patches here and its centre the chosen half's `(2a + b + c)/4`; the `+0xC` normal is the
/// triangle's, turned to face up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PatchTracker {
    /// the cached patch `+0x28` (its corners and flags word)
    patch: Option<(Vec3, Vec3, Vec3, u32)>,
    /// `+9`, the zone changed on the last update
    pub changed: bool,
    /// `+0x24` (→ `car+0x2C`), the zone word: the patch's flags word, 0 with no patch
    pub word: u32,
    /// `+0xC`, the patch normal (`Tracker::normal`)
    pub normal: Vec3,
    /// `car+0x3E8`, the plane normal 0x499520 keeps
    pub plane_normal: Vec3,
    /// `car+0x400`, the plane point (the patch centre) 0x499520 keeps; `.y` is `car+0x404`
    pub plane_point: Vec3,
}

impl Default for PatchTracker {
    /// A tracker with no patch — a wheel's `wheel+4` before its first `updateZone`.
    fn default() -> Self {
        Self::new(Vec3::ZERO)
    }
}

impl PatchTracker {
    /// A tracker with no patch yet, its plane `(0, 1, 0)` through `point` (the port's start value;
    /// the original's is whatever the car record held).
    pub fn new(point: Vec3) -> Self {
        Self { patch: None, changed: false, word: 0, normal: Vec3::Y, plane_normal: Vec3::Y, plane_point: point }
    }

    /// `Tracker::setSlice(s)` 0x473210's patch half: the cached patch index `+4 = −1`, the zone
    /// word `+0x24` and the changed flags `+8…+0xA` cleared — so the next `updateZone` finds a
    /// patch afresh and reports a change. The normal `+0xC` and the car's plane are left alone.
    pub fn forget_patch(&mut self) {
        self.patch = None;
        self.changed = false;
        self.word = 0;
    }

    /// `Tracker::updateZone(p, 1)` 0x474060.
    pub fn update_zone(&mut self, grid: &TriangleGrid, p: Vec3) {
        if let Some((a, b, c, w)) = self.patch
            && Triangle::new(a, b, c, w).contains_xz(p)
        {
            self.changed = false;
            return;
        }
        let old = self.patch;
        // `findPatch` 0x473240: the patch whose centre height is nearest `p.y`, the first of equals
        let best = grid.patches_at(p).map(|(t, _)| t).fold(None::<&Triangle>, |b, t| match b {
            Some(b) if (patch_centre_y(b) - p.y).abs() <= (patch_centre_y(t) - p.y).abs() => Some(b),
            _ => Some(t),
        });
        self.patch = best.map(|t| (t.a, t.b, t.c, t.surface));
        self.changed = self.patch != old;
        if let Some((a, b, c, w)) = self.patch {
            self.word = w & 0xFFFF;
            // 0x485F90: the edges are `f32` subtractions (0x485F99…0x485FD9), the cross 0x532880 (0x56E8F5, one rounding per
            // component) of `(v0 − v2)` and `(v1 − v0)` — the same plane as `(b − a) × (c − a)`, the negation exact — and
            // 0x5328D0 normalises with the reciprocal in the register
            let mut n = crate::x87::normalize_x87(crate::x87::cross_x87(b - a, c - a));
            if n.y < 0.0 {
                n = -n;
            }
            // The triangle patch's normal, `WTreeElem_Tri` vtbl+0x14 = 0x485F90 (what `Tracker::normal()`
            // 0x474320 caches at `+0xC`): the normalised cross product, then — 0x486010…0x486020 —
            // `if !(n.y < [0x5B3E0C]) { n.y = 0x3F7FF972 }`: the constant is that same bit pattern
            // (0.99990), so a patch flatter than that stores `n.y = 0.9999` and the vector is no longer
            // unit (`|n|` = 0.9999). Every flat patch's plane normal, `Car_placeAtSlice`'s up row and
            // the `BodyHeight` plane test (0x49C27D) read it.
            if n.y >= TRI_NORMAL_Y_CAP {
                n.y = TRI_NORMAL_Y_CAP;
            }
            self.normal = n;
        } else {
            self.word = 0;
        }
    }

    /// TEST GLUE (`NFS_PA_TRACE`'s `.whl` file): the cached patch's corners and flags word.
    pub fn patch_corners(&self) -> Option<(Vec3, Vec3, Vec3, u32)> {
        self.patch
    }

    /// The cached patch's plane height at `(x, z)` — `Tracker::point(0)` 0x4745F0 and
    /// `Tracker::normal()` 0x474420 into `p0.y − ((x − p0.x)·n.x + (z − p0.z)·n.z)/n.y`, the form
    /// 0x494480 and `Susp_update` (0x499C37…0x499C7B) evaluate. `None` with no patch.
    pub fn patch_height(&self, x: f32, z: f32) -> Option<f32> {
        let (p0, _, _, _) = self.patch?;
        let n = self.normal;
        Some(plane_height_x87(p0, n, x, z))
    }

    /// 0x499520, `Car_refreshGroundPlane`.
    /// Answers whether it got past the no-patch return (see [`Self::track`]).
    pub fn refresh_plane(&mut self) -> bool {
        let centre = self.patch.map(|(a, b, c, _)| patch_centre(a, b, c)).unwrap_or(Vec3::ZERO);
        if centre == Vec3::ZERO {
            return false;
        }
        self.plane_point = centre;
        if self.changed {
            self.plane_normal = self.normal;
        }
        true
    }

    /// `Car_placeAtSlice` 0x49B090's tracker part (0x49B14E…0x49B1F9, 0x49B2D2…0x49B30D):
    /// `updateZone(p, 1)`, then the plane point `car+0x400` = the mean of the patch's
    /// `point(0…3)` (a triangle's `point(3)` is `point(0)`) and the plane normal `car+0x3E8` = the
    /// patch normal — both unconditionally, unlike 0x499520. With no patch the port keeps the old
    /// plane (the original averages whatever `point(i)` returns then — not traced).
    pub fn seat(&mut self, grid: &TriangleGrid, p: Vec3) {
        self.update_zone(grid, p);
        if let Some((a, b, c, _)) = self.patch {
            self.plane_point = patch_centre(a, b, c);
            self.plane_normal = self.normal;
        }
    }

    /// 0x49AF70's part of it: `updateZone(pos, 1)` and, when the zone changed, 0x499520. Answers
    /// whether 0x499520 ran past its no-patch return (0x4995F8), i.e. also rewrote the slice
    /// vectors `car+0x3B8…` (0x4996A3…0x49971E) — which `Car_placeAtSlice` copies into the orientation.
    pub fn track(&mut self, grid: &TriangleGrid, pos: Vec3) -> bool {
        self.update_zone(grid, pos);
        if self.changed {
            return self.refresh_plane();
        }
        false
    }

    /// `p.y − ((x − q.x)·n.x + (z − q.z)·n.z)/n.y` on the kept plane, `Susp_update`'s fallback
    /// for a wheel with no usable patch (0x499BC4…0x499C2E, no roughness added): `car+0x3E8` when
    /// `car+0x3EC > 0.1`, else `(0, 1, 0)`, through `car+0x400`.
    pub fn plane_height(&self, x: f32, z: f32) -> f32 {
        let q = self.plane_point;
        let n = self.fallback_normal();
        plane_height_x87(q, n, x, z)
    }

    /// The normal of that fallback plane — `car+0x3E8` when `car+0x3EC > 0.1` (`[0x5B2604]`,
    /// 0x499BCA `test ah,0x41; jne`), else `(0, 1, 0)` (0x499BF3…0x499C01) — which the branch
    /// also leaves as the wheel's normal `wheel+0x4C` (0x499D0C…0x499D12: `n.x` is still on the
    /// FPU stack, `n.y`/`n.z` in `[esp+0x20]`/`[esp+0x24]`).
    pub fn fallback_normal(&self) -> Vec3 {
        if self.plane_normal.y > 0.1 { self.plane_normal } else { Vec3::Y }
    }
}

/// The patch centre `car+0x400` of 0x499520 (0x49953C…0x4995F2) and `Car_placeAtSlice` 0x49B090 (0x49B164…0x49B229): the
/// sum starts at 0 and takes `point(i) + sum` for `i = 0…3`, each step stored `f32` (the last step's register value is
/// scaled unrounded, the same bits since ×0.25 is exact), then `× 0.25`. `point(i)` is the patch's vertex `i mod 3`
/// (0x4745F0 → 0x486030, the pointers at `+0xC`), in the file's order `v0, v1, v2`; the port's triangle holds
/// `(a, b, c) = (v0, v2, v1)` (`nfs_assets::mesh` flips the file's winding), so the order is `((a + c) + b) + a`.
/// *(Corrected 2026-12-08: the port summed `(2a + b) + c`, 1 ulp off in `car+0x408` on the av4 dump; of the orders
/// `x, y, z, x` only the file's `v0, v1, v2, v0` gives the original's bits, `REFERENCE-2026-12-08-VYBLIP-GROUND.md`.)*
fn patch_centre(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    (((Vec3::ZERO + a) + c) + b + a) * 0.25
}

/// 0x499C37…0x499C77 (patch) and 0x499C09…0x499C2E (kept plane): `((−((x − q.x)·n.x)) − (z − q.z)·n.z) / n.y + q.y`, a
/// chain of `fsub` / `fmul` / `fdiv` / `fadd` in the register (control word 0x27F, 53-bit mantissa) with a single `fstp`
/// to `f32`: evaluated in `f64`, rounded once (REFERENCE-2026-10-31-HUMAN-DRIFT.md).
pub(crate) fn plane_height_x87(q: Vec3, n: Vec3, x: f32, z: f32) -> f32 {
    let (dx, dz) = (f64::from(x) - f64::from(q.x), f64::from(z) - f64::from(q.z));
    ((-(dx * f64::from(n.x)) - dz * f64::from(n.z)) / f64::from(n.y) + f64::from(q.y)) as f32
}

/// A patch's centre height, the key `findPatch` 0x473240 sorts by: the triangle's vtable +4
/// 0x485E40 answers `(v1 + v0 + v2)·[0x5B2680]` (the `f32` 1/3), one register chain with one `fstp` (0x485E62…0x485E74);
/// in the port's triangle `v0, v1, v2 = a, c, b` (see [`patch_centre`]).
fn patch_centre_y(t: &Triangle) -> f32 {
    let w = crate::x87::wide;
    (((w(t.c.y) + w(t.a.y)) + w(t.b.y)) * w(crate::x87::ONE_THIRD_F32)) as f32
}

/// The triangle's plane normal `(b − a) × (c − a)` when the point's plan lies inside the triangle's
/// ([`Triangle::contains_xz`], edges included) and the plane is not vertical (`|n.y| < 1e-9` is
/// skipped). The first half of every plan query: [`TriangleGrid::find_patch`],
/// [`TriangleGrid::find_patch_height`] and [`TriangleGrid::patches_where`].
#[inline]
fn plan_normal(t: &Triangle, p: Vec3) -> Option<Vec3> {
    if !t.contains_xz(p) {
        return None;
    }
    let n = (t.b - t.a).cross(t.c - t.a);
    if n.y.abs() < 1e-9 {
        return None;
    }
    Some(n)
}

/// The plane's height at the point: `h = a.y − ((p.x − a.x)·n.x + (p.z − a.z)·n.z) / n.y`
/// (0x4952A0…0x4952B6, 0x48A060).
#[inline]
fn plane_height(t: &Triangle, n: Vec3, p: Vec3) -> f32 {
    t.a.y - (n.x * (p.x - t.a.x) + n.z * (p.z - t.a.z)) / n.y
}

/// One original patch — a quadtree leaf entry (`RE/RENDERING.md` "What the tree holds") —
/// reconstructed from a [`TriangleGrid`]'s own triangles by [`TriangleGrid::patches`]. See that
/// method for the centroid formula and the extent gap.
#[derive(Debug, Clone)]
pub struct Patch {
    /// The `.crp` article this patch's `pr` primitive belongs to (`ArticleMeshes::index`).
    pub article: usize,
    /// The primitive's own position in that article's `ArticleGeometry::primitives`
    /// (`nfs_assets::mesh::MaterialMesh::prim_index`).
    pub primitive: usize,
    pub kind: PatchKind,
    /// Indices into [`TriangleGrid::triangles`]: one entry for [`PatchKind::Triangle`], two (in
    /// the grid's own emission order) for [`PatchKind::Quad`].
    pub tris: Vec<u32>,
    /// The patch centre (`RE/notes/suspension-collision.md` §1.2) — [`TriangleGrid::patches`]'s
    /// doc has the formula and its addresses.
    pub centroid: Vec3,
    /// The quadtree insert test's other half (`0x484320`'s vtable slot 2, `RE/RENDERING.md` "The
    /// accept test, read 2026-09-28"): the componentwise xz min/max of the patch's own *distinct*
    /// corners — 4 of them for a quad (`0x485630`), 3 for a triangle (`0x485EA0`); `y` is never
    /// read by either function, matching the accept test itself. `((min_x, min_z), (max_x,
    /// max_z))`.
    pub extent: ((f32, f32), (f32, f32)),
}

impl Entry for Patch {
    /// Vtable slot 1's xz components — [`Self::centroid`] already carries the CONFIRMED formula
    /// (`suspension-collision.md` §1.2); `y` is not part of the accept test (`0x484320` never
    /// reads it).
    fn centroid(&self) -> (f32, f32) {
        (self.centroid.x, self.centroid.z)
    }

    /// Vtable slot 2 (`0x485630`/`0x485EA0`) — [`Self::extent`].
    fn extent(&self) -> ((f32, f32), (f32, f32)) {
        self.extent
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
    pub surface: u32,
    /// The triangle's vertex colours interpolated at the hit, 0..1 per channel.
    pub color: [f32; 4],
}

/// The cell of the point `(x, z)` in an `nx × nz` grid of square cells of side `cell` whose corner
/// is `(min_x, min_z)`: floored, clamped to the grid on both sides (shared by the triangle grid and
/// the wall set).
#[inline]
pub(crate) fn grid_cell(min_x: f32, min_z: f32, cell: f32, nx: usize, nz: usize, x: f32, z: f32) -> (usize, usize) {
    ((((x - min_x) / cell).floor().max(0.0) as usize).min(nx - 1), (((z - min_z) / cell).floor().max(0.0) as usize).min(nz - 1))
}

/// Static triangle grid over the XZ plane.
#[derive(Debug, Clone)]
pub struct TriangleGrid {
    tris: Vec<Triangle>,
    cells: Vec<Vec<u32>>,
    min: Vec3,
    max: Vec3,
    cell_size: f32,
    nx: usize,
    nz: usize,
}

impl TriangleGrid {
    pub fn build(tris: Vec<Triangle>, cell_size: f32) -> Self {
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for t in &tris {
            for p in [t.a, t.b, t.c] {
                min = min.min(p);
                max = max.max(p);
            }
        }
        if tris.is_empty() {
            min = Vec3::ZERO;
            max = Vec3::ZERO;
        }
        let nx = (((max.x - min.x) / cell_size).ceil() as usize).max(1);
        let nz = (((max.z - min.z) / cell_size).ceil() as usize).max(1);
        let mut cells = vec![Vec::new(); nx * nz];
        for (i, t) in tris.iter().enumerate() {
            let (x0, z0) = Self::cell_of(min, cell_size, nx, nz, t.a.min(t.b).min(t.c));
            let (x1, z1) = Self::cell_of(min, cell_size, nx, nz, t.a.max(t.b).max(t.c));
            for z in z0..=z1 {
                for x in x0..=x1 {
                    cells[z * nx + x].push(i as u32);
                }
            }
        }
        Self { tris, cells, min, max, cell_size, nx, nz }
    }

    /// The grid's own triangles, in the order [`Self::build`] received them (article, then
    /// primitive, then within-primitive order — `nfs_assets::track::TrackGeometry::collision_grid`).
    pub fn triangles(&self) -> &[Triangle] {
        &self.tris
    }

    /// One entry per original patch (`0x4750B0`'s per-primitive walk, `RE/RENDERING.md` "What the
    /// tree holds") — quadtree prerequisite 1. Walks [`Self::triangles`] in order, using each
    /// triangle's [`PatchSource`]: a [`PatchKind::Triangle`] source is taken as one patch of one
    /// triangle; a [`PatchKind::Quad`] source is paired with the very next triangle (the two
    /// halves `nfs_assets::mesh::append_primitive` always emits back to back for one quad) into
    /// one patch of two triangles — reproducing the original's one-entry-per-quad counting instead
    /// of counting both halves separately. A triangle with `source: None` (built by
    /// [`Triangle::new`] — every test/scenario grid) is not a patch and is skipped.
    ///
    /// `centroid` is the address-confirmed patch-centre formula (`RE/notes/
    /// suspension-collision.md` §1.2: triangle `(a+b+c)/3`, `0x485E40`; quad `¼·Σ` of its four
    /// corners, `0x4855C0`) — what `Tracker::findPatch` 0x473240 and the quadtree insert test
    /// `0x484320`'s vtable slot 1 both read (the same out-param, used as a height key by one caller
    /// and an xz centroid by the other). For a quad, the four *distinct* corners are triangle 0's
    /// `a`/`b`/`c` plus triangle 1's `b` — `mesh.rs`'s corner order makes triangle 1's `a` and `c`
    /// the shared diagonal (triangle 0's `a` and `b`), proved by the unit test below against the
    /// real pipeline, not just asserted here.
    ///
    /// Closed 2026-09-28: the insert test's other half — a patch's own *extent* (vtable slot 2,
    /// `0x484320`'s `+8` call) — is now read (`RE/RENDERING.md` "The accept test, read
    /// 2026-09-28"): `0x485630` (quad) and `0x485EA0` (triangle) both fold the same *distinct*
    /// corners [`Self::patches`] already uses for the centroid into a componentwise xz min/max
    /// (`y`, offset `+4` of each vertex, is never read by either function — matching the accept
    /// test, which also never reads a centroid's or extent's `y`). [`Patch::extent`] carries it;
    /// [`Patch`] now implements [`crate::quadtree::Entry`].
    pub fn patches(&self) -> Vec<Patch> {
        fn xz_extent(pts: &[Vec3]) -> ((f32, f32), (f32, f32)) {
            let (mut min_x, mut min_z) = (f32::MAX, f32::MAX);
            let (mut max_x, mut max_z) = (f32::MIN, f32::MIN);
            for p in pts {
                min_x = min_x.min(p.x);
                min_z = min_z.min(p.z);
                max_x = max_x.max(p.x);
                max_z = max_z.max(p.z);
            }
            ((min_x, min_z), (max_x, max_z))
        }
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < self.tris.len() {
            let Some(src) = self.tris[i].source else {
                i += 1;
                continue;
            };
            match src.kind {
                PatchKind::Triangle => {
                    let t = &self.tris[i];
                    let extent = xz_extent(&[t.a, t.b, t.c]);
                    out.push(Patch { article: src.article, primitive: src.primitive, kind: src.kind, tris: vec![i as u32], centroid: (t.a + t.b + t.c) / 3.0, extent });
                    i += 1;
                }
                PatchKind::Quad => {
                    if i + 1 < self.tris.len() && self.tris[i + 1].source == Some(src) {
                        let (t0, t1) = (&self.tris[i], &self.tris[i + 1]);
                        let centroid = (t0.a + t0.b + t0.c + t1.b) / 4.0;
                        let extent = xz_extent(&[t0.a, t0.b, t0.c, t1.b]);
                        out.push(Patch { article: src.article, primitive: src.primitive, kind: src.kind, tris: vec![i as u32, (i + 1) as u32], centroid, extent });
                        i += 2;
                    } else {
                        // A lone quad-kind triangle with no partner — not reachable through
                        // `nfs_assets::mesh::article_parts` (a quad always emits its pair
                        // together), kept as a one-triangle patch rather than panicking.
                        let t = &self.tris[i];
                        let extent = xz_extent(&[t.a, t.b, t.c]);
                        out.push(Patch { article: src.article, primitive: src.primitive, kind: src.kind, tris: vec![i as u32], centroid: (t.a + t.b + t.c) / 3.0, extent });
                        i += 1;
                    }
                }
            }
        }
        out
    }

    /// The box every triangle lies in (zero for an empty grid).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.min, self.max)
    }

    fn cell_of(min: Vec3, cs: f32, nx: usize, nz: usize, p: Vec3) -> (usize, usize) {
        grid_cell(min.x, min.z, cs, nx, nz, p.x, p.z)
    }

    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// Nearest intersection along `dir` from `origin` within `max_dist`, searching the cells the
    /// ray's XZ bounding box covers (adequate for short wheel/wall rays).
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<Hit> {
        if self.tris.is_empty() {
            return None;
        }
        let end = origin + dir * max_dist;
        let (x0, z0) = Self::cell_of(self.min, self.cell_size, self.nx, self.nz, origin.min(end));
        let (x1, z1) = Self::cell_of(self.min, self.cell_size, self.nx, self.nz, origin.max(end));
        let mut best: Option<Hit> = None;
        for z in z0..=z1 {
            for x in x0..=x1 {
                for &ti in &self.cells[z * self.nx + x] {
                    let t = &self.tris[ti as usize];
                    if let Some((d, n, u, v)) = ray_triangle(origin, dir, t)
                        && d <= max_dist
                        && best.map(|b| d < b.distance).unwrap_or(true)
                    {
                        let w = 1.0 - u - v;
                        let ch = |k: usize| (t.colors[0][k] as f32 * w + t.colors[1][k] as f32 * u + t.colors[2][k] as f32 * v) / 255.0;
                        best = Some(Hit {
                            point: origin + dir * d,
                            normal: n,
                            distance: d,
                            surface: t.surface,
                            color: [ch(0), ch(1), ch(2), ch(3)],
                        });
                    }
                }
            }
        }
        best
    }

    /// `Tracker::findPatch` 0x473240 as `Tracker::updateZone` 0x474060 uses it: of the patches
    /// in the point's cell whose **plan** contains it (0x486090 / 0x485780 test the edges in the
    /// x-z plane only, 0x4860B9…0x486176) and whose flags word has a surface nibble
    /// (`word & 0xF`, 0x4732CC), the one whose **centre** height is nearest `p.y` — at any
    /// distance (0x4732D2…0x473303: vtable +4 is the patch centre, `(a + b + c)/3` for a triangle
    /// 0x485E40, `¼·Σ` of a quad's four points 0x4855C0; `|centre.y − p.y|`, a strict `<` keeps
    /// the first of equals). The word, or 0 when there is none (0x474060's
    /// `zoneWord = patch ? word : 0`). *(Until 2026-09-26 the port compared the plane's height
    /// at the point.)*
    ///
    /// The containment is exact: each edge's x-z cross product is stored as a float and tested
    /// as a signed integer (`jg` / `jl` on its bits, the patch's winding byte `+8` choosing the
    /// sign), so a point on an edge is inside and there is no epsilon.
    ///
    /// MEDIUM on two counts: the port's patches are the primitives' triangles, so a quad is
    /// its two halves and its centre each half's, and the tracker's `keep` (a cached patch
    /// that still contains the point is kept) is not carried — the nearest is taken every time.
    pub fn find_patch(&self, p: Vec3) -> u32 {
        if self.tris.is_empty() {
            return 0;
        }
        let (cx, cz) = Self::cell_of(self.min, self.cell_size, self.nx, self.nz, p);
        let mut best: Option<(f32, u32)> = None;
        for &ti in &self.cells[cz * self.nx + cx] {
            let t = &self.tris[ti as usize];
            if t.surface & 0xF == 0 {
                continue;
            }
            if plan_normal(t, p).is_none() {
                continue;
            }
            let d = (patch_centre_y(t) - p.y).abs();
            if best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, t.surface));
            }
        }
        best.map(|(_, w)| w).unwrap_or(0)
    }

    /// The same query as [`Self::find_patch`], also answering the chosen patch's **plane height**
    /// at the point — what `Car_wallCollide` 0x495020 needs: after `updateZone(corner, 1)` it
    /// evaluates the patch plane through vertex 0 (`Tracker::point(0)` 0x4745F0 and
    /// `Tracker::normal()` 0x474420) at the corner,
    /// `h = p0.y - ((p.x - p0.x)·n.x + (p.z - p0.z)·n.z) / n.y` (0x4952A0…0x4952B6), and skips the
    /// corner when `|h - car+0x334| <= 4.0` (`[0x5B2404]`, 0x4952B9…0x4952D9).
    ///
    /// `None` when no drivable patch contains the point in plan — then the wall test runs.
    pub fn find_patch_height(&self, p: Vec3) -> Option<(u32, f32)> {
        if self.tris.is_empty() {
            return None;
        }
        let (cx, cz) = Self::cell_of(self.min, self.cell_size, self.nx, self.nz, p);
        let mut best: Option<(f32, u32, f32)> = None;
        for &ti in &self.cells[cz * self.nx + cx] {
            let t = &self.tris[ti as usize];
            if t.surface & 0xF == 0 {
                continue;
            }
            let Some(n) = plan_normal(t, p) else { continue };
            let h = plane_height(t, n, p);
            let d = (patch_centre_y(t) - p.y).abs();
            if best.map(|(bd, _, _)| d < bd).unwrap_or(true) {
                best = Some((d, t.surface, h));
            }
        }
        best.map(|(_, w, h)| (w, h))
    }

    /// The ground colour a car is lit by, `0x4746A0`: the car's tracker copied (12 dwords, 0x4746A7…0x4746B2), `updateZone(pos, 1)`
    /// 0x474060 on the copy — so the patch is [`Self::find_patch`]'s: a **drivable** patch (`word & 0xF`, 0x4732CC) whose plan
    /// contains the point, the centre height nearest `p.y` — then 0x474700 on its vertex colour words (`vt+0x28`), blended
    /// barycentrically in the x-z plane at the point (0x474610, 0x48A060), each channel clamped to 1. `None` with no patch, where
    /// 0x474700 answers its white default (`[ebp−0x48…−0x3C] = 1.0`, the `je 0x474A5C` at 0x47472A).
    ///
    /// A road decal laid over the road with a flags word of no surface nibble — the finish line's chequered `fini` strip (word
    /// 0x0000 over `rda1`'s 0xC001 on alps) — is never the tracker's patch, so it never lights the car. *(Until 2026-11-13 the port
    /// lit the car by the topmost triangle a ray met, [`Self::ground`]: the white strip made the car flash brighter while it
    /// crossed the finish line.)*
    ///
    /// Same MEDIUM as [`Self::find_patch`]: a quad is its two triangles, and the tracker copy's cached patch (`keep`) is not
    /// carried — the nearest is taken every time.
    pub fn patch_color(&self, p: Vec3) -> Option<[f32; 4]> {
        // `findPatch` 0x473240: the strict `<` keeps the first of equals
        let mut best: Option<(f32, &Triangle)> = None;
        for (t, _) in self.patches_at(p) {
            let d = (patch_centre_y(t) - p.y).abs();
            if best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, t));
            }
        }
        let (_, t) = best?;
        // barycentric weights of the point's plan in the triangle's
        let area = |a: Vec3, b: Vec3, c: Vec3| (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x);
        let full = area(t.a, t.b, t.c);
        if full == 0.0 {
            return None;
        }
        let (wa, wb) = (area(p, t.b, t.c) / full, area(t.a, p, t.c) / full);
        let wc = 1.0 - wa - wb;
        let ch = |k: usize| ((t.colors[0][k] as f32 * wa + t.colors[1][k] as f32 * wb + t.colors[2][k] as f32 * wc) / 255.0).min(1.0);
        Some([ch(0), ch(1), ch(2), ch(3)])
    }

    /// Every patch of the point's cell with a surface nibble (`word & 0xF`) whose plan contains
    /// the point, with its plane height there — the list 0x473650 builds (its radius only picks
    /// the cells, 0x484630; the footprint test vt+0xC and the nibble 0x473705 pick the patches) and
    /// 0x48A060's `h = −(n·v0 … )/n.y` on it. Same MEDIUM as [`Self::find_patch`]: a quad is its two
    /// triangles.
    pub fn patches_at(&self, p: Vec3) -> impl Iterator<Item = (&Triangle, f32)> + '_ {
        self.patches_where(p, |w| w & 0xF != 0)
    }

    /// [`Self::patches_at`] with another test on the flags word — 0x473420, the ceiling list, keeps
    /// the words with bit 15 set and **no** surface nibble (0x4734D6…0x4734E5).
    pub fn patches_where<'a>(&'a self, p: Vec3, keep: impl Fn(u32) -> bool + 'a) -> impl Iterator<Item = (&'a Triangle, f32)> + 'a {
        let cell = if self.tris.is_empty() {
            &[][..]
        } else {
            let (cx, cz) = Self::cell_of(self.min, self.cell_size, self.nx, self.nz, p);
            &self.cells[cz * self.nx + cx][..]
        };
        cell.iter().filter_map(move |&ti| {
            let t = &self.tris[ti as usize];
            if !keep(t.surface) {
                return None;
            }
            let n = plan_normal(t, p)?;
            Some((t, plane_height(t, n, p)))
        })
    }

    /// Ground under (x, z): highest surface below `y_from` within `depth`.
    pub fn ground(&self, x: f32, y_from: f32, z: f32, depth: f32) -> Option<Hit> {
        self.raycast(Vec3::new(x, y_from, z), Vec3::NEG_Y, depth)
    }

    /// `Tracker::overhead` 0x473330 (`race-logic.md` §12), read to the instruction: over the patches of the cell `p` falls in
    /// whose plan contains `p` (vtbl+0xC), the height `c.y − p.y` of the patch's **centroid** (vtbl+4 = 0x485E40,
    /// `((v1 + v0) + v2)·f32(1/3)` per component, one `fstp`) minus the position's `y` in the register (0x4733B1…0x4733B5);
    /// skipped at or below 3.5 (`[0x5B38EC]`, 0x4733B8 `test ah,0x41; jne`), kept when below the best so far (`f32`, from
    /// 1e38, 0x473344; 0x4733C5 `test ah,1; je` — the first of equals stays); answers the kept patch's flags word
    /// (`word [patch+0xA]`, 0x4733F9), 0 with none.
    ///
    /// The original's tree holds no patch of a material whose flags fit `0xF0` (wall class only, or decor 0): the track
    /// load builds its patches a second time with the flag argument 1 (0x48839F `push 1`, after the `.edg` is loaded or
    /// rebuilt, right before `insertAll` 0x4883BC), and with that flag 0x4753C8…0x4753D0 (`test edi, 0xFFFFFF0F; jne`)
    /// skips every such primitive. This port's grid keeps those triangles (for its rays), so the walk skips them here;
    /// `findPatch`'s nibble test drops them anyway, this is the one reader that would see them. The port's surface keeps
    /// the flags' low 16 bits, and no shipped material sets a higher one.
    /// *(Until 2026-12-08 the port cast a ray upward from `y + 3.5`, measured the plane at the point and counted the
    /// wall-only triangles: an opponent under an autobahn rock face read covered (flags 0x60) and took the dry speed
    /// table, `RE/notes/REFERENCE-2026-12-08-PHYS-SCEN.md`, wet1 tick 1792.)*
    pub fn overhead_word(&self, p: Vec3) -> u16 {
        let mut best = OVERHEAD_NONE;
        let mut word = 0u16;
        for (t, _) in self.patches_where(p, |s| s & 0xFF0F != 0) {
            let h = f64::from(patch_centre_y(t)) - f64::from(p.y);
            if h > f64::from(OVERHEAD_CLEARANCE) && h < f64::from(best) {
                best = h as f32;
                word = (t.surface & 0xFFFF) as u16;
            }
        }
        word
    }

    /// What is over the point: the **lowest** surface more than `clearance` above `(x, y, z)`,
    /// within `depth` of it.
    ///
    /// This is the shape of the original's enclosure query 0x473330, which walks the patches of the
    /// quadtree cell the position falls in, keeps those whose height above the position is more
    /// than 3.5 m, and returns the flags word of the lowest one (`race-logic.md` §12).
    pub fn ceiling(&self, x: f32, y: f32, z: f32, clearance: f32, depth: f32) -> Option<Hit> {
        self.raycast(Vec3::new(x, y + clearance, z), Vec3::Y, depth)
    }
}

/// Möller–Trumbore, two-sided. Returns (distance, unit normal facing the ray origin, u, v) where
/// `u`/`v` are the barycentric weights of `b` and `c`.
fn ray_triangle(o: Vec3, d: Vec3, t: &Triangle) -> Option<(f32, Vec3, f32, f32)> {
    let e1 = t.b - t.a;
    let e2 = t.c - t.a;
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-8 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - t.a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let dist = e2.dot(q) * inv;
    if dist <= 0.0 {
        return None;
    }
    let mut n = e1.cross(e2).normalize();
    if n.dot(d) > 0.0 {
        n = -n;
    }
    Some((dist, n, u, v))
}

#[cfg(test)]
mod plan_guard;

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(y: f32) -> Vec<Triangle> {
        let (a, b, c, d) = (Vec3::new(-10.0, y, -10.0), Vec3::new(10.0, y, -10.0), Vec3::new(10.0, y, 10.0), Vec3::new(-10.0, y, 10.0));
        vec![Triangle::new(a, b, c, 7), Triangle::new(a, c, d, 7)]
    }

    #[test]
    fn ground_hit_on_flat_quad() {
        let g = TriangleGrid::build(quad(1.5), 5.0);
        let h = g.ground(0.5, 10.0, -3.0, 20.0).unwrap();
        assert!((h.point.y - 1.5).abs() < 1e-5);
        assert!((h.normal - Vec3::Y).length() < 1e-5);
        assert_eq!(h.surface, 7);
        assert!(g.ground(50.0, 10.0, 50.0, 20.0).is_none());
    }

    /// 0x485F90: a triangle patch flatter than `[0x5B3E0C]` (0.9999) reports `n.y = 0.9999`, not unit.
    #[test]
    fn a_flat_triangle_patch_normal_is_capped_at_0_9999() {
        let g = TriangleGrid::build(quad(1.5), 5.0);
        let mut t = PatchTracker::default();
        t.update_zone(&g, Vec3::new(0.5, 1.5, -3.0));
        assert_eq!(t.normal.y.to_bits(), 0x3F7F_F972);
        assert!(t.normal.x == 0.0 && t.normal.z == 0.0);
        // a 10 % slope is under the cap and stays normalised
        let (a, b, c) = (Vec3::new(-10.0, 0.0, -10.0), Vec3::new(10.0, 2.0, -10.0), Vec3::new(10.0, 2.0, 10.0));
        let g = TriangleGrid::build(vec![Triangle::new(a, b, c, 7)], 5.0);
        let mut t = PatchTracker::default();
        t.update_zone(&g, Vec3::new(5.0, 1.0, -5.0));
        assert!((t.normal.length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn picks_nearest_surface() {
        let mut t = quad(0.0);
        t.extend(quad(2.0));
        let g = TriangleGrid::build(t, 5.0);
        let h = g.ground(0.0, 10.0, 0.0, 20.0).unwrap();
        assert!((h.point.y - 2.0).abs() < 1e-5);
    }

    /// `Tracker::findPatch` 0x473240: the drivable patch nearest in height over the point, at any
    /// height; a surface nibble of 0 is skipped; nothing under the point answers 0.
    #[test]
    fn find_patch_takes_the_nearest_drivable_patch() {
        let mut t = quad(0.0);
        t.extend(quad(40.0).into_iter().map(|mut q| {
            q.surface = 0x13;
            q
        }));
        t.extend(quad(3.0).into_iter().map(|mut q| {
            q.surface = 0x20;
            q
        }));
        let g = TriangleGrid::build(t, 5.0);
        assert_eq!(g.find_patch(Vec3::new(1.0, 2.0, 1.0)), 7, "the wall class at 3 m is not a surface");
        assert_eq!(g.find_patch(Vec3::new(1.0, 30.0, 1.0)), 0x13, "no height window");
        assert_eq!(g.find_patch(Vec3::new(1.0, -100.0, 1.0)), 7);
        assert_eq!(g.find_patch(Vec3::new(30.0, 0.0, 30.0)), 0, "off the patches");
    }

    /// 0x4746A0: the car's ground colour is the drivable patch's (`word & 0xF`), interpolated in plan — a decal 10 cm over the
    /// road with no surface nibble (the finish line's `fini`, word 0) is not it, though a ray down meets it first; off every
    /// patch, `None` (0x474700's white).
    #[test]
    fn the_ground_colour_skips_a_decal_without_a_surface_nibble() {
        let mut t: Vec<Triangle> = quad(0.0)
            .into_iter()
            .map(|mut q| {
                q.colors = [[152, 112, 128, 255], [152, 112, 128, 255], [152, 112, 128, 255]];
                q
            })
            .collect();
        t.extend(quad(0.1).into_iter().map(|mut q| {
            q.surface = 0;
            q.colors = [[248; 4]; 3];
            q
        }));
        let g = TriangleGrid::build(t, 5.0);
        let p = Vec3::new(1.0, 0.5, 2.0);
        assert_eq!(g.ground(p.x, p.y + 2.0, p.z, 20.0).unwrap().color[0], 248.0 / 255.0, "the ray meets the decal");
        let c = g.patch_color(p).unwrap();
        assert!((c[0] - 152.0 / 255.0).abs() < 1e-6 && (c[1] - 112.0 / 255.0).abs() < 1e-6 && (c[2] - 128.0 / 255.0).abs() < 1e-6);
        assert!(g.patch_color(Vec3::new(30.0, 0.0, 30.0)).is_none());
        // the blend is the plan barycentric one: a vertex's own colour at the vertex
        let mut q = quad(0.0);
        q[0].colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        let g = TriangleGrid::build(q, 5.0);
        let at_b = g.patch_color(Vec3::new(10.0, 0.0, -10.0)).unwrap();
        assert_eq!((at_b[0], at_b[1], at_b[2]), (0.0, 1.0, 0.0));
    }

    /// 0x474060 + 0x499520: the plane point is the patch centre `(2a + b + c)/4`, kept while the
    /// cached patch still holds the point and kept again when the point leaves every patch.
    #[test]
    fn the_tracker_keeps_the_patch_centre() {
        let g = TriangleGrid::build(quad(1.5), 5.0);
        let mut t = PatchTracker::new(Vec3::ZERO);
        t.track(&g, Vec3::new(5.0, 2.0, -3.0));
        // the first triangle (a, b, c) = (−10,−10), (10,−10), (10,10): centre (−10+10+10−10)/4 …
        assert!(t.changed && t.word == 7);
        assert_eq!(t.plane_point, Vec3::new(0.0, 1.5, -5.0));
        // a flat patch's normal is capped at n.y = 0.9999 (0x486010 / [0x5B3E0C]), not (0, 1, 0)
        assert_eq!(t.plane_normal, Vec3::new(0.0, TRI_NORMAL_Y_CAP, 0.0));
        // still inside the same triangle: nothing changes
        t.track(&g, Vec3::new(6.0, 2.0, -4.0));
        assert!(!t.changed);
        // off every patch: no word, the old plane stays
        t.track(&g, Vec3::new(50.0, 2.0, 50.0));
        assert!(t.changed && t.word == 0);
        assert_eq!(t.plane_point, Vec3::new(0.0, 1.5, -5.0));
        assert!((t.plane_height(30.0, 30.0) - 1.5).abs() < 1e-6);
    }

    /// Quadtree prerequisite 1 (quad identity): a quad's two triangles,
    /// tagged with the same [`PatchSource`] by `nfs_assets::track::TrackGeometry::collision_grid`,
    /// come back as ONE [`Patch`] of two triangles — not two — matching the original's `0x4853C0`
    /// counting a quad as one tree entry; the patch centre is the confirmed `¼·Σ` of its four
    /// distinct corners, not a mean of all six triangle corners (which would double-count the
    /// shared diagonal).
    #[test]
    fn a_quads_two_triangles_are_one_patch() {
        // the four corners of a unit square in the xz plane, and the two triangles
        // `nfs_assets::mesh::append_primitive` emits for one quad (0, 2, 1) then (0, 3, 2) — see
        // that function's corner-order derivation in `TriangleGrid::patches`'s doc.
        let (v0, v1, v2, v3) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0));
        let quad_src = PatchSource { article: 3, primitive: 1, kind: PatchKind::Quad };
        let tri_src = PatchSource { article: 3, primitive: 2, kind: PatchKind::Triangle };
        let tris = vec![
            Triangle { a: v0, b: v2, c: v1, surface: 1, colors: [[255; 4]; 3], source: Some(quad_src) },
            Triangle { a: v0, b: v3, c: v2, surface: 1, colors: [[255; 4]; 3], source: Some(quad_src) },
            Triangle { a: Vec3::new(5.0, 0.0, 5.0), b: Vec3::new(6.0, 0.0, 5.0), c: Vec3::new(5.0, 0.0, 6.0), surface: 2, colors: [[255; 4]; 3], source: Some(tri_src) },
            Triangle::new(Vec3::ZERO, Vec3::X, Vec3::Z, 3), // no source: not a patch, must be skipped
        ];
        let g = TriangleGrid::build(tris, 20.0);
        let patches = g.patches();
        assert_eq!(patches.len(), 2, "the quad's pair collapses to one patch, the untagged triangle is skipped");

        let quad_patch = &patches[0];
        assert_eq!(quad_patch.kind, PatchKind::Quad);
        assert_eq!((quad_patch.article, quad_patch.primitive), (3, 1));
        assert_eq!(quad_patch.tris, vec![0, 1], "both triangle indices, in emission order");
        let expected_centroid = (v0 + v1 + v2 + v3) / 4.0;
        assert!((quad_patch.centroid - expected_centroid).length() < 1e-6, "¼·Σ of the four distinct corners, 0x4855C0");
        assert_eq!(quad_patch.extent, ((0.0, 0.0), (1.0, 1.0)), "xz min/max of the four distinct corners, 0x485630");
        assert_eq!(Entry::centroid(quad_patch), (0.5, 0.5));
        assert_eq!(Entry::extent(quad_patch), ((0.0, 0.0), (1.0, 1.0)));

        let tri_patch = &patches[1];
        assert_eq!(tri_patch.kind, PatchKind::Triangle);
        assert_eq!((tri_patch.article, tri_patch.primitive), (3, 2));
        assert_eq!(tri_patch.tris, vec![2]);
        assert_eq!(tri_patch.extent, ((5.0, 5.0), (6.0, 6.0)), "xz min/max of the triangle's three corners, 0x485EA0");
    }

    /// The quadtree accept test's extent half (`0x484320`'s vtable slot 2), read 2026-09-28: a
    /// synthetic quad whose corners are NOT axis-aligned with the naive per-triangle bounding box,
    /// to pin that [`Patch::extent`] is the *quad's own* four distinct corners (`0x485630`), not
    /// some other fold — and that `y` is ignored exactly like the centroid and the accept test
    /// itself never read it (`0x485630`'s min/max loops only ever touch offsets `+0` and `+8` of
    /// each vertex).
    #[test]
    fn patch_extent_is_the_quads_own_corners_xz_only() {
        // a non-square quad: (0,-3)(4,7)(9,2)(2,y=100,-1) with wildly different heights per
        // corner, so a bug that folded `y` into the extent, or used only one triangle's three
        // corners instead of all four distinct ones, would show up immediately.
        let v0 = Vec3::new(0.0, 1.0, -3.0);
        let v1 = Vec3::new(4.0, 50.0, 7.0);
        let v2 = Vec3::new(9.0, -20.0, 2.0);
        let v3 = Vec3::new(2.0, 100.0, -1.0);
        let quad_src = PatchSource { article: 0, primitive: 0, kind: PatchKind::Quad };
        // emission order (0, 2, 1) then (0, 3, 2) — `TriangleGrid::patches`'s corner-order doc —
        // so the four distinct corners are t0.a, t0.b, t0.c, t1.b = v0, v2, v1, v3.
        let tris = vec![
            Triangle { a: v0, b: v2, c: v1, surface: 1, colors: [[255; 4]; 3], source: Some(quad_src) },
            Triangle { a: v0, b: v3, c: v2, surface: 1, colors: [[255; 4]; 3], source: Some(quad_src) },
        ];
        let g = TriangleGrid::build(tris, 20.0);
        let patches = g.patches();
        assert_eq!(patches.len(), 1);
        let p = &patches[0];
        // x: min(0,4,9,2)=0, max=9 — z: min(-3,7,2,-1)=-3, max=7 — y (1,50,-20,100) never enters.
        assert_eq!(p.extent, ((0.0, -3.0), (9.0, 7.0)));
        assert_eq!(Entry::extent(p), ((0.0, -3.0), (9.0, 7.0)));
    }
}
