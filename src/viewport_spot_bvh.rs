//! Texture-packed, stackless per-mesh BVHs for the experimental spotlight
//! bounce. CPU positions are retained only for bounded opaque rigid meshes.
//! Geometry is shared between instances; transforms do not rebuild trees.
use super::*;
use std::collections::BTreeMap;
const MAX_TRIANGLES: usize = crate::import::GLTF_TRIANGLES;
pub(super) const MAX_INSTANCES:usize=64;
const LEAF:usize=8;
const WIDTH:u32=2048;
// Each leaf packs an offset and a length in a single numeric f32.
// A zero-based length saves one bit, keeping all keys exactly representable
// even beyond the old 2^20-face boundary. Match spot_bvh_visible in WGSL.
const _: () = assert!(LEAF == 8 && MAX_TRIANGLES <= (1 << 24) / LEAF);
fn leaf_key(first: usize, count: usize) -> f32 {
    debug_assert!((1..=LEAF).contains(&count) && first + count <= MAX_TRIANGLES);
    (first * LEAF + (count - 1)) as f32
}

// Three position texels per face plus two per BVH node. For n >= 2
// this fits 4n (SAH children contain at least four faces). A single
// triangle has a root leaf and needs five, not four, texels.
fn atlas_cost(faces: usize) -> usize {
    faces * 4 + usize::from(faces == 1)
}
type Triangle=[Vec3;3];
type Texel=[f32;4];

pub(super) fn opaque_triangles(mesh:&Mesh,textured:bool)->std::sync::Arc<[Triangle]> {
    if mesh.rig.is_some() || mesh.vertices.len()>MAX_TRIANGLES*3 {return std::sync::Arc::from([]);}
    let mut out=Vec::with_capacity(mesh.vertices.len()/3);
    let mut append=|vertices:&[Vertex]|{
        out.extend(vertices.chunks_exact(3).map(|t|[Vec3::from_array(t[0].position),Vec3::from_array(t[1].position),Vec3::from_array(t[2].position)])
            .filter(|t|t.iter().all(|p|p.is_finite())));
    };
    if !textured {append(&mesh.vertices);}
    else {
        for p in &mesh.primitives {
            if p.first%3!=0 || p.count%3!=0 || mesh.materials.get(p.material).is_none_or(|m|m.uses_blending()||m.alpha_cutoff.is_some()){continue;}
            if let Some(end)=p.first.checked_add(p.count){
                if let Some(v)=mesh.vertices.get(p.first as usize..end as usize){append(v);}
            }
        }
    }
    if out.len()>MAX_TRIANGLES{return std::sync::Arc::from([]);}
    out.into()
}

#[derive(Clone,Copy,Debug)]
struct Range {nodes:u32,count:u32,triangles:u32,#[cfg(test)] triangle_count:usize}
#[derive(Clone,Copy)]
struct Face {p:Triangle,centre:Vec3,lo:Vec3,hi:Vec3}
impl Face {
    fn new(p:Triangle)->Self {
        Self{p,centre:(p[0]+p[1]+p[2])/3.,lo:p[0].min(p[1]).min(p[2]),hi:p[0].max(p[1]).max(p[2])}
    }
}
// Binned surface-area heuristic: minimize expected child intersections,
// not just the number of triangles on each side. Limit imbalance and keep
// >=4 faces per non-root leaf so the existing four-texels/triangle budget
// remains conservative even for strongly clustered geometry.
const BINS:usize=12;
#[derive(Clone,Copy)]
struct Bin {lo:Vec3,hi:Vec3,count:usize}
impl Bin {
    fn empty()->Self {Self{lo:Vec3::splat(f32::INFINITY),hi:Vec3::splat(f32::NEG_INFINITY),count:0}}
    fn add(&mut self,f:&Face){self.lo=self.lo.min(f.lo);self.hi=self.hi.max(f.hi);self.count+=1;}
    fn merge(self,b:Self)->Self{Self{lo:self.lo.min(b.lo),hi:self.hi.max(b.hi),count:self.count+b.count}}
    fn cost(self)->f32 {
        if self.count==0{return 0.;}
        let d=(self.hi-self.lo).max(Vec3::ZERO);
        (d.x*d.y+d.y*d.z+d.z*d.x)*self.count as f32
    }
}
fn bin_index(x:f32,lo:f32,scale:f32)->usize {(((x-lo)*scale) as usize).min(BINS-1)}
fn sah_split(faces:&mut [Face],clo:Vec3,chi:Vec3)->usize {
    let span=chi-clo;
    let min_side=4.max(faces.len()/8);
    let mut best:Option<(f32,usize,usize,f32)>=None;
    for axis in 0..3 {
        if span[axis]<=1e-7{continue;}
        let scale=BINS as f32/span[axis];
        let mut bins=[Bin::empty();BINS];
        for f in faces.iter(){bins[bin_index(f.centre[axis],clo[axis],scale)].add(f);}
        let mut suffix=[Bin::empty();BINS];
        suffix[BINS-1]=bins[BINS-1];
        for i in (0..BINS-1).rev(){suffix[i]=bins[i].merge(suffix[i+1]);}
        let mut left=Bin::empty();
        for i in 0..BINS-1 {
            left=left.merge(bins[i]);let right=suffix[i+1];
            if left.count<min_side||right.count<min_side{continue;}
            let score=left.cost()+right.cost();
            if score.is_finite()&&best.is_none_or(|(old,_,_,_)|score<old){best=Some((score,axis,i,scale));}
        }
    }
    if let Some((_,axis,split,scale))=best {
        let mut mid=0;
        for i in 0..faces.len(){
            if bin_index(faces[i].centre[axis],clo[axis],scale)<=split{faces.swap(mid,i);mid+=1;}
        }
        if mid>=min_side&&faces.len()-mid>=min_side{return mid;}
    }
    let axis=if span.x>=span.y.max(span.z){0}else if span.y>=span.z{1}else{2};
    let mid=faces.len()/2;
    faces.select_nth_unstable_by(mid,|a,b|a.centre[axis].total_cmp(&b.centre[axis]));
    mid
}
fn tree(nodes:&mut Vec<[Texel;2]>,faces:&mut [Face],first:usize) {
    let (mut lo,mut hi)=(Vec3::splat(f32::INFINITY),Vec3::splat(f32::NEG_INFINITY));
    let (mut clo,mut chi)=(lo,hi);
    for f in faces.iter(){lo=lo.min(f.lo);hi=hi.max(f.hi);clo=clo.min(f.centre);chi=chi.max(f.centre);}
    let index=nodes.len();nodes.push([[0.;4];2]);
    let leaf=if faces.len()<=LEAF {leaf_key(first, faces.len())} else {
        let mid=sah_split(faces,clo,chi);
        let (left,right)=faces.split_at_mut(mid);
        tree(nodes,left,first);tree(nodes,right,first+mid);
        -1.
    };
    // Preorder escape points to the first node outside this subtree.
    nodes[index]=[(lo-Vec3::splat(0.00001)).extend(nodes.len() as f32).to_array(),
        (hi+Vec3::splat(0.00001)).extend(leaf).to_array()];
}
fn pack(out:&mut Vec<Texel>,triangles:&[Triangle])->Range {
    let mut faces:Vec<_>=triangles.iter().copied().map(Face::new).collect();
    let mut nodes=Vec::new();tree(&mut nodes,&mut faces,0);
    let range=Range{nodes:out.len() as u32,count:nodes.len() as u32,triangles:(out.len()+2*nodes.len()) as u32,#[cfg(test)] triangle_count:faces.len()};
    for node in nodes{out.extend(node);}
    for f in faces{out.extend(f.p.map(|p|p.extend(0.).to_array()));}
    range
}
fn texture(device:&wgpu::Device,width:u32,height:u32)->wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor{label:Some("spot diffuse occlusion BVH"),size:wgpu::Extent3d{
        width,height,depth_or_array_layers:1},mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,
        format:wgpu::TextureFormat::Rgba32Float,usage:wgpu::TextureUsages::TEXTURE_BINDING|wgpu::TextureUsages::COPY_DST,view_formats:&[]})
}
pub(super) struct Cache {
    pub(super) view:wgpu::TextureView,
    packed:Vec<Texel>,
    ranges:BTreeMap<u64,Range>,
    resident:bool,
    #[cfg(test)] pub(super) builds:u32,
}
impl Cache {
    pub(super) fn new(device:&wgpu::Device)->Self {
        Self{view:texture(device,1,1).create_view(&Default::default()),packed:Vec::new(),ranges:BTreeMap::new(),resident:false,
            #[cfg(test)] builds:0}
    }
    #[cfg(test)]
    pub(super) fn stats(&self)->(usize,usize,usize){
        (self.ranges.len(),self.ranges.values().map(|r|r.triangle_count).sum(),
            if self.resident{self.packed.len()*16}else{0})
    }
    pub(super) fn clear_gpu(&mut self,device:&wgpu::Device)->bool {
        if !self.resident{return false;}
        self.view=texture(device,1,1).create_view(&Default::default());self.resident=false;true
    }
    // Records are one inverse model-view matrix plus node/triangle addresses.
    // A rigid actor can move and share its tree with other copies.
    pub(super) fn prepare(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,instances:&[Instance<'_>],
        lamp:Vec3,view_inverse:Mat4,records:&mut [Texel])->(usize,bool) {
        let mut candidates=instances.iter().filter(|i|!i.mesh.bounce_triangles.is_empty()&&i.mesh.skin.is_none()&&i.mesh.deformation_key.is_none())
            .filter_map(|i|{
                let b=i.mesh.draw_bounds?;
                let centre=i.transform.transform_point3((b.min+b.max)*0.5);
                let inverse=i.transform.inverse()*view_inverse;
                inverse.is_finite().then_some((centre.distance_squared(lamp),i,inverse))
            }).collect::<Vec<_>>();
        candidates.sort_by(|a,b|a.0.total_cmp(&b.0));
        let max_edge=device.limits().max_texture_dimension_2d;
        let width=WIDTH.min(max_edge);
        let capacity = width as usize * max_edge as usize;
        let mut texels = 0usize;
        let mut unique:BTreeMap<u64,&[Triangle]>=BTreeMap::new();
        let mut selected=Vec::new();let mut total=0usize;
        for (_,i,inverse) in candidates{
            if selected.len()>=MAX_INSTANCES {break;}
            if !unique.contains_key(&i.mesh.id){
                let tris=&i.mesh.bounce_triangles;
                let cost = atlas_cost(tris.len());
                if total + tris.len() > MAX_TRIANGLES || texels + cost > capacity { continue; }
                texels += cost;
                total += tris.len();
                unique.insert(i.mesh.id,tris);
            }
            selected.push((i.mesh.id,inverse));
        }
        if unique.is_empty(){self.packed.clear();self.ranges.clear();return (0,self.clear_gpu(device));}
        let rebuild=!self.ranges.keys().eq(unique.keys());
        if rebuild{
            self.packed.clear();self.ranges.clear();
            // Avoid successive reallocations as large meshes are packed.
            // Never keep a partially built atlas if reservation fails.
            let padded = texels.next_multiple_of(width as usize);
            if self.packed.try_reserve_exact(padded).is_err() {
                return (0, self.clear_gpu(device));
            }
            for (id,triangles) in unique{
                let r=pack(&mut self.packed,triangles);self.ranges.insert(id,r);
            }
            #[cfg(test)] {self.builds+=1;}
        }
        let dirty=rebuild||!self.resident;
        if dirty{
            let height=(self.packed.len() as u32).div_ceil(width);
            debug_assert!(height<=max_edge);
            let tex=texture(device,width,height);
            // Padded upload rows are needed for arbitrary final row lengths.
            self.packed.resize((width*height) as usize,[0.;4]);
            queue.write_texture(tex.as_image_copy(),bytemuck::cast_slice(&self.packed),
                wgpu::TexelCopyBufferLayout{offset:0,bytes_per_row:Some(width*16),rows_per_image:Some(height)},
                wgpu::Extent3d{width,height,depth_or_array_layers:1});
            self.view=tex.create_view(&Default::default());self.resident=true;
        }
        for (idx,(id,inverse)) in selected.iter().enumerate(){
            let r=self.ranges[id];let base=idx*5;
            records[base..base+4].copy_from_slice(&inverse.to_cols_array_2d());
            records[base+4]=[r.nodes as f32,r.count as f32,r.triangles as f32,0.];
        }
        (selected.len(),dirty)
    }
}

#[cfg(test)]
#[test]
fn spot_bvh_packed_preorder_covers_every_triangle() {
    let triangles:Vec<_>=(0..257).map(|i|{let x=i as f32;[Vec3::new(x,0.,0.),Vec3::new(x,1.,0.),Vec3::new(x,0.,1.)]}).collect();
    let mut packed=vec![[0.;4];3];
    let r=pack(&mut packed,&triangles);
    assert_eq!(r.nodes,3);assert_eq!(packed[r.nodes as usize][3] as u32,r.count);
    let mut seen=vec![false;triangles.len()];
    for n in 0..r.count {
        let a=packed[(r.nodes+n*2) as usize];let b=packed[(r.nodes+n*2+1) as usize];
        assert!((n+1..=r.count).contains(&(a[3] as u32)));
        if b[3]>=0.{
            let key=b[3] as usize;let start=key/LEAF;let count=key%LEAF+1;
            assert!((1..=LEAF).contains(&count));
            for slot in start..start+count {assert!(!seen[slot]);seen[slot]=true;
                for v in 0..3{let q=packed[r.triangles as usize+slot*3+v];for axis in 0..3{assert!(q[axis]>=a[axis]&&q[axis]<=b[axis]);}}
            }
        }
    }
    assert!(seen.iter().all(|x|*x));assert_eq!(packed.len(),r.triangles as usize+triangles.len()*3);
}

#[cfg(test)]
#[test]
fn spot_bvh_sah_separates_clusters_and_bounds_atlas() {
    // A median would group near and far faces in one child. SAH should
    // separate the two clusters while keeping leaves large enough to cap VRAM.
    let mut faces:Vec<_>=(0..80).map(|i|{
        let x=if i<20 {i as f32*0.01}else{100.+(i-20) as f32*0.01};
        Face::new([Vec3::new(x,0.,0.),Vec3::new(x,1.,0.),Vec3::new(x,0.,1.)])
    }).collect();
    let clo=faces.iter().map(|f|f.centre).fold(Vec3::splat(f32::INFINITY),Vec3::min);
    let chi=faces.iter().map(|f|f.centre).fold(Vec3::splat(f32::NEG_INFINITY),Vec3::max);
    let mid=sah_split(&mut faces,clo,chi);
    assert_eq!(mid,20);
    assert!(faces[..mid].iter().all(|f|f.centre.x<1.));
    assert!(faces[mid..].iter().all(|f|f.centre.x>99.));
    // Include degenerate centroid distributions, and small leaves.
    for n in 1..513 {
        let mut packed=Vec::new();
        let source:Vec<_>=(0..n).map(|i|faces[i%faces.len()].p).collect();
        let r=pack(&mut packed,&source);
        assert!(packed.len()<=atlas_cost(n));
        assert_eq!(r.triangle_count,n);
        if n>LEAF{assert!(packed.len()<=4*n);}
    }
}

#[cfg(test)]
#[test]
fn spot_leaf_addresses_are_exact_across_large_mesh_boundaries() {
    for count in 1..=LEAF {
        for first in [0, 999_999, (1 << 20) - 1, 1 << 20, 1_499_048, MAX_TRIANGLES - count] {
            let key = leaf_key(first, count) as u32;
            assert_eq!(key / 8, first as u32);
            assert_eq!((key % 8) + 1, count as u32);
        }
    }
    assert_eq!(atlas_cost(1), 5);
    assert!(atlas_cost(MAX_TRIANGLES) < 1 << 24);
    assert!(atlas_cost(MAX_TRIANGLES) <= WIDTH as usize * 4096);
}
