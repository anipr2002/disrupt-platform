/**
 * What a robot looks like, for the robots whose makers publish it: meshes for each link
 * of its kinematics, drawn in the Scene in place of the boxes its driver reports.
 *
 * viam-server gives a part's links and the shapes it plans with, not what the part
 * looks like. For a robot listed here, the app ships its maker's meshes, keyed by the
 * same link names its driver uses, and draws each from where that link starts. The
 * boxes stay what is planned with; the meshes only show the robot as it is.
 *
 * Shipped: the Unitree G1 (29 joints), from Unitree's own description
 * (`scripts/robot-meshes/build.sh`; Unitree's licence beside the file). The file's
 * layout is written there, in `unitree_g1.py`.
 */

/** One link's mesh, in the link's own frame. */
export interface MeshPart {
  /** x, y, z of each corner, in millimetres. */
  positions: Float32Array;
  /** Three corners a triangle. */
  indices: Uint16Array;
  /** How light it is in its maker's description, from 0 for black to 1 for white. */
  shade: number;
}

/** A robot's meshes, by link name. */
export type MeshSet = ReadonlyMap<string, MeshPart>;

const MAGIC = "DRMS";
const VERSION = 1;

/**
 * The mesh set each model's links take. Only models whose link names and frames are
 * those of the maker's description: erh/viam-unitree's G1 body and arms follow
 * Unitree's `g1_29dof.urdf` joint for joint, and Disrupt's simulated humanoid its
 * `g1_29dof_rev_1_0.urdf`, the same links within 10 mm.
 */
const SETS: Readonly<Record<string, string>> = {
  "erh:viam-unitree:g1-body": "unitree-g1-29dof",
  "erh:viam-unitree:g1-left-arm": "unitree-g1-29dof",
  "erh:viam-unitree:g1-right-arm": "unitree-g1-29dof",
  // Disrupt's simulated G1 takes its frames from Unitree's g1_29dof_rev_1_0.urdf, whose
  // links are these meshes' links; its waist and shoulders sit up to 10 mm from where
  // g1_29dof.urdf puts them, too little to see.
  "disrupt:sim:humanoid-body": "unitree-g1-29dof",
  "disrupt:sim:humanoid-arm": "unitree-g1-29dof",
};

/** The mesh set a model's links take, or null for one the app has none for. */
export function meshSetOf(model: string | null | undefined): string | null {
  return (model && SETS[model]) || null;
}

/** Each component that has meshes, with its set, in the order given. */
export function meshSetsOf(
  resources: readonly { name: string; model?: string | null }[],
): Array<[string, string]> {
  return resources.flatMap((r) => {
    const set = meshSetOf(r.model);
    return set ? [[r.name, set] as [string, string]] : [];
  });
}

/** Where the app keeps a mesh set: beside its own pages, so it works offline. */
export function meshUrl(set: string): string {
  return `/robots/${set}.bin`;
}

/** A light part in the Scene's light grey, a dark one in a darker grey: shade, not colour. */
export function partColour(shade: number): number {
  return shade >= 0.5 ? 0xd4d4d8 /* zinc-300 */ : 0x71717a /* zinc-500 */;
}

/** Reads a mesh set file. Throws if it is not one, is newer, or is cut short. */
export function decodeMeshSet(buffer: ArrayBuffer): MeshSet {
  const view = new DataView(buffer);
  let at = 0;
  const need = (bytes: number) => {
    if (at + bytes > buffer.byteLength)
      throw new Error("The mesh set is cut short.");
  };
  const align = () => {
    at += (4 - (at % 4)) % 4;
  };

  const magic =
    buffer.byteLength >= 4
      ? new TextDecoder().decode(new Uint8Array(buffer, 0, 4))
      : "";
  if (magic !== MAGIC) throw new Error("This file is not a mesh set.");
  need(12);
  const version = view.getUint32(4, true);
  if (version !== VERSION)
    throw new Error(
      `The mesh set is version ${version}; this app reads ${VERSION}.`,
    );
  const count = view.getUint32(8, true);
  at = 12;

  const parts = new Map<string, MeshPart>();
  for (let p = 0; p < count; p++) {
    need(2);
    const length = view.getUint16(at, true);
    at += 2;
    need(length);
    const name = new TextDecoder().decode(new Uint8Array(buffer, at, length));
    at += length;
    align();
    need(12);
    const shade = view.getFloat32(at, true);
    const vertices = view.getUint32(at + 4, true);
    const indices = view.getUint32(at + 8, true);
    at += 12;
    need(vertices * 12);
    // Copied out, so a part does not keep the whole file alive, and is aligned.
    const positions = new Float32Array(buffer.slice(at, at + vertices * 12));
    at += vertices * 12;
    need(indices * 2);
    const triangles = new Uint16Array(buffer.slice(at, at + indices * 2));
    at += indices * 2;
    align();
    parts.set(name, { positions, indices: triangles, shade });
  }
  return parts;
}

/**
 * The mesh for a frame's link: from the set its component takes (`meshSetsOf`), if that
 * set has loaded and has the link; otherwise null, and the link keeps its shape.
 */
export function meshLookup(
  sets: readonly (readonly [string, string])[],
  loaded: ReadonlyMap<string, MeshSet>,
): (frame: string, link: string) => MeshPart | null {
  const setOf = new Map(sets);
  return (frame, link) => {
    const set = setOf.get(frame);
    return (set && loaded.get(set)?.get(link)) || null;
  };
}

const fetched = new Map<string, Promise<MeshSet>>();

/** A mesh set, fetched from the app's own files once and kept. */
export function loadMeshSet(set: string): Promise<MeshSet> {
  let loading = fetched.get(set);
  if (!loading) {
    loading = fetch(meshUrl(set))
      .then((response) => {
        if (!response.ok)
          throw new Error(`The meshes for ${set} are not in this build.`);
        return response.arrayBuffer();
      })
      .then(decodeMeshSet);
    // A failure is not kept, so a later Scene tries again.
    loading.catch(() => fetched.delete(set));
    fetched.set(set, loading);
  }
  return loading;
}
