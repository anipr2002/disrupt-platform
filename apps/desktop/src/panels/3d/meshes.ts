/**
 * The meshes a URDF or a marker names, loaded from their bytes with three.js's own
 * loaders (STL, COLLADA, OBJ, glTF), each fetched once through the panel's processor:
 * the window's security policy lets the page reach no file, package or web address
 * itself. No WebAssembly: a glTF compressed with Draco or meshopt is refused, saying so.
 *
 * The world here is z-up, as ROS's is. three.js's COLLADA loader turns a z-up file to
 * y-up, so its scene is turned back; glTF is y-up by its specification and is turned
 * to z-up, as Foxglove turns it.
 */

import * as THREE from "three";
import { ColladaLoader } from "three/examples/jsm/loaders/ColladaLoader.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { OBJLoader } from "three/examples/jsm/loaders/OBJLoader.js";
import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";

/** What a mesh is drawn in when it has no colours of its own: zinc-300, as shapes are. */
export const MESH_GREY = 0xd4d4d8;

/** A loaded mesh, or why it could not be. */
export type Loaded =
  | { state: "loading" }
  | { state: "ready"; object: THREE.Object3D; ownMaterials: boolean }
  | { state: "failed"; why: string };

const utf8 = new TextDecoder();

/** The file's kind, by its name's extension, lower case without the dot. */
export function extensionOf(url: string): string {
  const path = url.split(/[?#]/)[0];
  const dot = path.lastIndexOf(".");
  return dot < 0 ? "" : path.slice(dot + 1).toLowerCase();
}

function grey(): THREE.Material {
  return new THREE.MeshStandardMaterial({
    color: MESH_GREY,
    roughness: 0.85,
    metalness: 0,
  });
}

/** Turns a y-up scene into the z-up world, keeping any turn the loader gave it. */
function zUp(object: THREE.Object3D): THREE.Object3D {
  const holder = new THREE.Group();
  holder.add(object);
  holder.rotation.x = Math.PI / 2;
  holder.updateMatrixWorld(true);
  return holder;
}

/** Loads a mesh from its bytes; `url` names its kind and where its textures are. */
export async function parseMesh(
  url: string,
  bytes: ArrayBuffer,
): Promise<{ object: THREE.Object3D; ownMaterials: boolean }> {
  const base = url.slice(0, url.lastIndexOf("/") + 1);
  switch (extensionOf(url)) {
    case "stl": {
      const geometry = new STLLoader().parse(bytes);
      geometry.computeVertexNormals();
      const colours = geometry.getAttribute("color") !== undefined;
      const material = grey();
      if (colours) (material as THREE.MeshStandardMaterial).vertexColors = true;
      return {
        object: new THREE.Mesh(geometry, material),
        ownMaterials: colours,
      };
    }
    case "dae": {
      const collada = new ColladaLoader().parse(utf8.decode(bytes), base);
      if (!collada) throw new Error("the COLLADA file could not be read");
      // The loader turns a Z_UP file a quarter turn to y-up; turned back, it is as
      // written. A Y_UP file is turned to z-up, as Foxglove honours the up axis.
      const scene = collada.scene;
      scene.updateMatrixWorld(true);
      return { object: zUp(scene), ownMaterials: true };
    }
    case "obj": {
      const object = new OBJLoader().parse(utf8.decode(bytes));
      return { object, ownMaterials: true };
    }
    case "glb":
    case "gltf": {
      const gltf = await new GLTFLoader().parseAsync(bytes, base);
      return { object: zUp(gltf.scene), ownMaterials: true };
    }
    default:
      throw new Error(
        `"${url}" is not a mesh this panel reads; it reads STL, COLLADA (.dae), OBJ and glTF`,
      );
  }
}

/** Every mesh asked for, by URL, loaded once. */
export class MeshCache {
  private readonly meshes = new Map<string, Loaded>();

  constructor(
    private readonly fetchAsset: (url: string) => Promise<ArrayBuffer>,
    /** Called when a mesh finishes loading or fails, so the view is drawn again. */
    private readonly onSettled: () => void,
  ) {}

  /** The mesh at `url`, starting to fetch it the first time it is asked for. */
  get(url: string): Loaded {
    let found = this.meshes.get(url);
    if (!found) {
      found = { state: "loading" };
      this.meshes.set(url, found);
      this.fetchAsset(url)
        .then((bytes) => parseMesh(url, bytes))
        .then(
          ({ object, ownMaterials }) => {
            this.meshes.set(url, { state: "ready", object, ownMaterials });
          },
          (error: unknown) => {
            this.meshes.set(url, {
              state: "failed",
              why: error instanceof Error ? error.message : String(error),
            });
          },
        )
        .finally(this.onSettled);
    }
    return found;
  }

  /** The meshes that could not be loaded, and why. */
  failures(): { url: string; why: string }[] {
    const out: { url: string; why: string }[] = [];
    for (const [url, loaded] of this.meshes) {
      if (loaded.state === "failed") out.push({ url, why: loaded.why });
    }
    return out;
  }

  /** Forgets every mesh, as when the source changes; ones still loading land unused. */
  clear(): void {
    for (const loaded of this.meshes.values()) {
      if (loaded.state === "ready") disposeObject(loaded.object);
    }
    this.meshes.clear();
  }
}

/** Frees an object's geometries, materials and textures. */
export function disposeObject(object: THREE.Object3D): void {
  object.traverse((child) => {
    const mesh = child as THREE.Mesh;
    mesh.geometry?.dispose();
    const materials = Array.isArray(mesh.material)
      ? mesh.material
      : mesh.material
        ? [mesh.material]
        : [];
    for (const material of materials) {
      for (const value of Object.values(material)) {
        if (value instanceof THREE.Texture) value.dispose();
      }
      material.dispose();
    }
  });
}
