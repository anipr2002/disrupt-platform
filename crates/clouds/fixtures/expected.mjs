// Decodes every Draco payload in a folder with Google's decoder, exactly as Foxglove's app
// does, and writes the cloud it makes of each: `<name>.json` (its stride and fields, or the
// error it refused the payload with) and `<name>.bin` (its points).
//
//   npm install --prefix "$TMP/draco3d" draco3d@1.5.7
//   DRACO3D="$TMP/draco3d/node_modules/draco3d" node crates/clouds/fixtures/expected.mjs \
//       crates/clouds/fixtures/draco crates/clouds/fixtures/expected
//
// draco3d 1.5.7's `draco_decoder.wasm` is byte for byte the WebAssembly Foxglove's app
// ships for this (`assets/draco_decoder-DsQ12WqX.wasm`, SHA-256 2516a4e4…a0da3a, read on
// 2026-11-29). What follows the decode is the app's worker
// (`WorkerCompressedPointCloudDecoder.worker-DHPkl4iP.js`), written out readably; the
// minified name of each of its functions is given beside its counterpart here.

import { createRequire } from "node:module";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, basename } from "node:path";

const require = createRequire(import.meta.url);
const draco3d = require(process.env.DRACO3D ?? "draco3d");

// `Tn`.
const SAFETY_LIMIT = 268435456;

// foxglove.PackedElementField.NumericType.
const NumericType = {
  UINT8: 1,
  INT8: 2,
  UINT16: 3,
  INT16: 4,
  UINT32: 5,
  INT32: 6,
  FLOAT32: 7,
  FLOAT64: 8,
};

// `$t` and `en`: what each Draco data type becomes, and how to read it off the heap.
function typeInfo(draco, dataType) {
  const table = new Map([
    [draco.DT_INT8, [1, NumericType.INT8, Int8Array, "HEAP8"]],
    [draco.DT_UINT8, [1, NumericType.UINT8, Uint8Array, "HEAPU8"]],
    [draco.DT_INT16, [2, NumericType.INT16, Int16Array, "HEAP16"]],
    [draco.DT_UINT16, [2, NumericType.UINT16, Uint16Array, "HEAPU16"]],
    [draco.DT_INT32, [4, NumericType.INT32, Int32Array, "HEAP32"]],
    [draco.DT_UINT32, [4, NumericType.UINT32, Uint32Array, "HEAPU32"]],
    [draco.DT_FLOAT32, [4, NumericType.FLOAT32, Float32Array, "HEAPF32"]],
    [draco.DT_FLOAT64, [8, NumericType.FLOAT64, Float64Array, "HEAPF64"]],
  ]);
  const info = table.get(dataType);
  if (!info) {
    throw new Error(`Unsupported Draco attribute data type: ${dataType}`);
  }
  const [bytesPerElement, numericType, ArrayType, heap] = info;
  return { bytesPerElement, numericType, dracoDataType: dataType, ArrayType, heap };
}

// `Pn`.
function componentNames(name, components) {
  if (components <= 1) {
    return [name];
  }
  const axes =
    components === 2
      ? ["x", "y"]
      : components === 3
        ? ["x", "y", "z"]
        : components === 4
          ? ["x", "y", "z", "w"]
          : undefined;
  return Array.from({ length: components }, (_, i) => `${name}_${axes?.[i] ?? `${i}`}`);
}

// `Fn`.
function unique(names, taken) {
  return names.map((name) => {
    let candidate = name;
    let n = 1;
    while (taken.has(candidate)) {
      candidate = `${name}_${n}`;
      n++;
    }
    taken.add(candidate);
    return candidate;
  });
}

// `Nn`.
function metadataName(decoder, pc, attributeId, querier) {
  const metadata = decoder.GetAttributeMetadata?.(pc, attributeId);
  if (querier && metadata && metadata.ptr !== 0) {
    for (const key of ["name", "attribute_name"]) {
      if (querier.HasEntry(metadata, key)) {
        const value = querier.GetStringEntry(metadata, key).trim();
        if (value !== "") {
          return value;
        }
      }
    }
  }
  return undefined;
}

// `Mn`.
function fieldNames(draco, decoder, pc, attributeId, attribute, querier) {
  const components = attribute.num_components();
  if (attribute.attribute_type() === draco.COLOR && (components === 3 || components === 4)) {
    return components === 3 ? ["red", "green", "blue"] : ["red", "green", "blue", "alpha"];
  }
  const name =
    metadataName(decoder, pc, attributeId, querier)?.trim() || `attribute_${attribute.unique_id()}`;
  return componentNames(name, components);
}

// `zn`.
function attributeValues(draco, decoder, pc, attribute, points) {
  const info = typeInfo(draco, attribute.data_type());
  const count = points * attribute.num_components();
  if (count === 0) {
    return new info.ArrayType();
  }
  const bytes = count * info.bytesPerElement;
  const ptr = draco._malloc(bytes);
  try {
    if (decoder.GetAttributeDataArrayForAllPoints(pc, attribute, info.dracoDataType, bytes, ptr) !== true) {
      throw new Error("Draco attribute decoding failed");
    }
    return new info.ArrayType(draco[info.heap].buffer, ptr, count).slice();
  } finally {
    draco._free(ptr);
  }
}

// `Bn`.
function writer(view, numericType) {
  switch (numericType) {
    case NumericType.INT8:
      return (at, v) => view.setInt8(at, v);
    case NumericType.UINT8:
      return (at, v) => view.setUint8(at, v);
    case NumericType.INT16:
      return (at, v) => view.setInt16(at, v, true);
    case NumericType.UINT16:
      return (at, v) => view.setUint16(at, v, true);
    case NumericType.INT32:
      return (at, v) => view.setInt32(at, v, true);
    case NumericType.UINT32:
      return (at, v) => view.setUint32(at, v, true);
    case NumericType.FLOAT32:
      return (at, v) => view.setFloat32(at, v, true);
    case NumericType.FLOAT64:
      return (at, v) => view.setFloat64(at, v, true);
    default:
      throw new Error(`Unsupported packed field numeric type: ${numericType}`);
  }
}

// `An`, given the payload (`It` of the message's `data`), with `jn`, `Rn` and `Ln` inline.
function decode(draco, payload) {
  if (payload.byteLength === 0) {
    return { point_stride: 0, fields: [], data: new Uint8Array() };
  }
  const buffer = new draco.DecoderBuffer();
  const decoder = new draco.Decoder();
  const pc = new draco.PointCloud();
  const querier = draco.MetadataQuerier ? new draco.MetadataQuerier() : undefined;
  try {
    buffer.Init(new Int8Array(payload.buffer, payload.byteOffset, payload.byteLength), payload.byteLength);
    if (decoder.GetEncodedGeometryType(buffer) !== draco.POINT_CLOUD) {
      throw new Error("Draco payload does not contain a point cloud");
    }
    const status = decoder.DecodeBufferToPointCloud(buffer, pc);
    if (!status.ok() || pc.ptr === 0) {
      throw new Error(`Draco decoding failed: ${status.error_msg()}`);
    }
    const points = pc.num_points();
    const positionId = decoder.GetAttributeId(pc, draco.POSITION);
    if (positionId < 0) {
      throw new Error("Draco payload is missing a POSITION attribute");
    }
    const position = decoder.GetAttribute(pc, positionId);
    if (
      position.attribute_type() !== draco.POSITION ||
      position.data_type() !== draco.DT_FLOAT32 ||
      position.num_components() !== 3
    ) {
      throw new Error("Draco POSITION attribute must decode to a 3-component float32 vector");
    }
    const columns = [
      { attribute: position, names: ["x", "y", "z"], info: typeInfo(draco, position.data_type()) },
    ];
    const taken = new Set(columns[0].names);
    for (let id = 0; id < pc.num_attributes(); id++) {
      if (id === positionId) {
        continue;
      }
      const attribute = decoder.GetAttribute(pc, id);
      if (attribute.ptr === 0) {
        continue;
      }
      const info = typeInfo(draco, attribute.data_type());
      const names = unique(fieldNames(draco, decoder, pc, id, attribute, querier), taken);
      columns.push({ attribute, names, info });
    }
    const stride = columns.reduce((sum, c) => sum + c.names.length * c.info.bytesPerElement, 0);
    const length = points * stride;
    if (!Number.isSafeInteger(length) || length < 0) {
      throw new Error(`Decoded point cloud byte length is invalid: ${length}`);
    }
    if (length > SAFETY_LIMIT) {
      throw new Error(`Decoded point cloud exceeds the ${SAFETY_LIMIT}-byte safety limit`);
    }
    const fields = [];
    let offset = 0;
    for (const column of columns) {
      for (const name of column.names) {
        fields.push({ name, offset, type: column.info.numericType });
        offset += column.info.bytesPerElement;
      }
    }
    const data = new Uint8Array(length);
    const view = new DataView(data.buffer);
    let at = 0;
    for (const column of columns) {
      const values = attributeValues(draco, decoder, pc, column.attribute, points);
      const count = points * column.names.length;
      if (values.length !== count) {
        throw new Error(`Draco attribute ${column.names[0]} decoded ${values.length} values for ${count} components`);
      }
      const write = writer(view, column.info.numericType);
      const n = column.names.length;
      const size = column.info.bytesPerElement;
      for (let p = 0; p < points; p++) {
        const base = p * stride + at;
        for (let c = 0; c < n; c++) {
          write(base + c * size, values[p * n + c] ?? 0);
        }
      }
      at += n * size;
    }
    return { point_stride: stride, fields, data };
  } finally {
    if (querier != null) {
      draco.destroy(querier);
    }
    draco.destroy(pc);
    draco.destroy(decoder);
    draco.destroy(buffer);
  }
}

const [from, to] = process.argv.slice(2);
const draco = await draco3d.createDecoderModule({});
for (const file of readdirSync(from).filter((f) => f.endsWith(".drc")).sort()) {
  const name = basename(file, ".drc");
  const payload = new Uint8Array(readFileSync(join(from, file)));
  let summary;
  try {
    const cloud = decode(draco, payload);
    writeFileSync(join(to, `${name}.bin`), cloud.data);
    summary = { point_stride: cloud.point_stride, fields: cloud.fields };
    console.log(`${name}: ${cloud.data.length / (cloud.point_stride || 1)} points, ${cloud.fields.map((f) => f.name).join(" ")}`);
  } catch (error) {
    summary = { error: error.message };
    console.log(`${name}: ${error.message}`);
  }
  writeFileSync(join(to, `${name}.json`), `${JSON.stringify(summary, null, 2)}\n`);
}
