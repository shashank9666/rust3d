//! Integrations for external Rust ecosystem crates:
//! - `meshopt`: vertex cache & index optimization
//! - `rapier3d`: rigid-body physics simulation
//! - `fastnoise-lite`: procedural noise generation
//! - `landmass`: navmesh & character pathfinding
//! - `block-mesh`: greedy/culled voxel chunk meshing

use block_mesh::ndshape::ConstShape3u32;
use block_mesh::{greedy_quads, GreedyQuadsBuffer, MergeVoxel, Voxel, VoxelVisibility, RIGHT_HANDED_Y_UP_CONFIG};
use fastnoise_lite::{FastNoiseLite, NoiseType};
use rapier3d::prelude::*;

/// Optimizes a triangle index buffer for GPU vertex cache locality using `meshopt`.
pub fn optimize_mesh_indices(indices: &[u32], vertex_count: usize) -> Vec<u32> {
    meshopt::optimize_vertex_cache(indices, vertex_count)
}

/// Samples 2D procedural OpenSimplex2 noise in `[-1.0, 1.0]` using `fastnoise-lite`.
pub fn sample_terrain_noise(seed: i32, frequency: f32, x: f32, z: f32) -> f32 {
    let mut noise = FastNoiseLite::with_seed(seed);
    noise.set_noise_type(Some(NoiseType::OpenSimplex2));
    noise.set_frequency(Some(frequency));
    noise.get_noise_2d(x, z)
}

/// Minimal `rapier3d` rigid-body physics world for simulation steps.
pub struct PhysicsWorld {
    pub pipeline: PhysicsPipeline,
    pub gravity: Vector<f32>,
    pub integration_parameters: IntegrationParameters,
    pub island_manager: IslandManager,
    pub broad_phase: DefaultBroadPhase,
    pub narrow_phase: NarrowPhase,
    pub rigid_body_set: RigidBodySet,
    pub collider_set: ColliderSet,
    pub impulse_joint_set: ImpulseJointSet,
    pub multibody_joint_set: MultibodyJointSet,
    pub ccd_solver: CCDSolver,
}

impl PhysicsWorld {
    pub fn new(gravity_y: f32) -> Self {
        Self {
            pipeline: PhysicsPipeline::new(),
            gravity: vector![0.0, gravity_y, 0.0],
            integration_parameters: IntegrationParameters::default(),
            island_manager: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            rigid_body_set: RigidBodySet::new(),
            collider_set: ColliderSet::new(),
            impulse_joint_set: ImpulseJointSet::new(),
            multibody_joint_set: MultibodyJointSet::new(),
            ccd_solver: CCDSolver::new(),
        }
    }

    /// Adds a dynamic sphere body and returns its handle.
    pub fn add_dynamic_sphere(&mut self, pos: [f32; 3], radius: f32) -> RigidBodyHandle {
        let rb = RigidBodyBuilder::dynamic()
            .translation(vector![pos[0], pos[1], pos[2]])
            .build();
        let handle = self.rigid_body_set.insert(rb);
        let collider = ColliderBuilder::ball(radius).restitution(0.5).build();
        self.collider_set
            .insert_with_parent(collider, handle, &mut self.rigid_body_set);
        handle
    }

    /// Steps the physics simulation forward by one frame.
    pub fn step(&mut self) {
        self.pipeline.step(
            &self.gravity,
            &self.integration_parameters,
            &mut self.island_manager,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.rigid_body_set,
            &mut self.collider_set,
            &mut self.impulse_joint_set,
            &mut self.multibody_joint_set,
            &mut self.ccd_solver,
            None,
            &(),
            &(),
        );
    }
}

/// Creates a `landmass` navigation archipelago with a simple 3D coordinate system.
pub fn create_nav_archipelago() -> landmass::Archipelago<landmass::XYZ> {
    landmass::Archipelago::new(landmass::AgentOptions::default_for_agent_radius(0.5))
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct SimpleVoxel(pub bool);

impl Voxel for SimpleVoxel {
    fn get_visibility(&self) -> VoxelVisibility {
        if self.0 {
            VoxelVisibility::Opaque
        } else {
            VoxelVisibility::Empty
        }
    }
}

impl MergeVoxel for SimpleVoxel {
    type MergeValue = bool;
    fn merge_value(&self) -> Self::MergeValue {
        self.0
    }
}

/// Meshes a 16x16x16 voxel chunk (padded to 18x18x18) using `block-mesh` greedy quads,
/// returning the total number of generated quads.
pub fn count_voxel_chunk_quads(voxels: &[SimpleVoxel; 18 * 18 * 18]) -> usize {
    type ChunkShape = ConstShape3u32<18, 18, 18>;
    let mut buffer = GreedyQuadsBuffer::new(voxels.len());
    greedy_quads(
        voxels,
        &ChunkShape {},
        [0; 3],
        [17; 3],
        &RIGHT_HANDED_Y_UP_CONFIG.faces,
        &mut buffer,
    );
    buffer.quads.num_quads()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_meshopt_optimize_indices() {
        let indices = vec![0, 1, 2, 2, 3, 0];
        let optimized = optimize_mesh_indices(&indices, 4);
        assert_eq!(optimized.len(), 6);
    }

    #[test]
    fn test_fastnoise_lite_sampling() {
        let v = sample_terrain_noise(42, 0.05, 12.5, -4.2);
        assert!((-1.0..=1.0).contains(&v));
    }

    #[test]
    fn test_rapier3d_gravity_step() {
        let mut world = PhysicsWorld::new(-9.81);
        let sphere = world.add_dynamic_sphere([0.0, 10.0, 0.0], 0.5);
        for _ in 0..10 {
            world.step();
        }
        let y = world.rigid_body_set[sphere].translation().y;
        assert!(y < 10.0, "sphere should fall under gravity, got y={y}");
    }

    #[test]
    fn test_landmass_archipelago() {
        let mut arch = create_nav_archipelago();
        arch.update(1.0 / 60.0);
    }

    #[test]
    fn test_block_mesh_greedy_quads() {
        let mut voxels = [SimpleVoxel(false); 18 * 18 * 18];
        // Place a single solid voxel at (1, 1, 1)
        let idx = 1 + 18 * (1 + 18 * 1);
        voxels[idx] = SimpleVoxel(true);
        let quads = count_voxel_chunk_quads(&voxels);
        assert_eq!(quads, 6, "a single isolated voxel should produce 6 quads");
    }
}
