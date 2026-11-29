// foxglove-sdk a1f0d77, rust/foxglove/src/draco.rs, under its MIT licence
// (../../LICENSE-foxglove-sdk). Unchanged but for four edits, so that it builds without the
// rest of the SDK: `PointCloud` is ours (main.rs), `encode_draco` is public,
// `compress_point_cloud` and `impl PointCloud`, which only wrap it in a message, are left
// out, and with them `bytes::Bytes`. The doc links to them no longer resolve.
#![allow(dead_code, rustdoc::broken_intra_doc_links)]

//! Draco point-cloud compression.
//!
//! This module provides [`compress_point_cloud`], which encodes a
//! [`PointCloud`] into a Draco-compressed
//! [`CompressedPointCloud`] (`format = "draco"`).
//!
//! At least two of the `x`, `y`, and `z` fields are required; they are combined into a
//! single 3-component float32 POSITION attribute (what the Foxglove app's Draco decoder
//! requires), with a missing axis padded with 0.0. Every other
//! field becomes a single-component generic Draco attribute with its native numeric type:
//! integer fields are always copied losslessly, and float32 fields are quantized with the
//! same setting as positions (or copied losslessly with
//! [`DracoEncodeOptions::lossless`]).
//!
//! Two encoding methods are available (see [`DracoMethod`]). The default kd-tree encoding
//! compresses best, but reorders points and cannot encode float64 fields: a non-empty
//! cloud containing one (other than `x`/`y`/`z`, which are narrowed into the float32
//! POSITION attribute) is rejected when quantization is requested. Sequential encoding
//! ([`DracoMethod::Sequential`]) preserves point order and copies float64 fields
//! losslessly, at a lower compression ratio.

use draco_core::draco_types::DataType;
use draco_core::encoder_buffer::EncoderBuffer;
use draco_core::encoder_options::EncoderOptions;
use draco_core::geometry_attribute::{GeometryAttributeType, PointAttribute};
use draco_core::point_cloud::PointCloud as DracoCloud;
use draco_core::point_cloud_encoder::PointCloudEncoder;

use draco_core::metadata::Metadata;

use crate::PointCloud;

/// Draco point-cloud encoding method.
///
/// Selected with [`DracoEncodeOptionsBuilder::method`]; the default is
/// [`DracoMethod::KdTree`]. Lossless options ([`DracoEncodeOptions::lossless`]) always
/// encode sequentially, since kd-tree encoding requires quantization.
///
/// Quantization applies to positions and every float32 field under both methods, and
/// integer fields are copied losslessly under both; the methods differ in point order,
/// float64 support, and compression ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DracoMethod {
    /// kd-tree encoding: the best compression ratios, but points are reordered, and
    /// float64 fields cannot be encoded (see [`DracoEncodeError::UnquantizableField`]).
    #[default]
    KdTree,
    /// Sequential encoding: preserves point order and copies float64 fields losslessly,
    /// at a lower compression ratio than kd-tree.
    Sequential,
}

impl DracoMethod {
    /// The method value Draco's `EncoderOptions` expects.
    fn code(self) -> i32 {
        match self {
            DracoMethod::Sequential => 0,
            DracoMethod::KdTree => 1,
        }
    }
}

/// The maximum supported value for [`DracoEncodeOptionsBuilder::quantization_bits`].
pub const MAX_QUANTIZATION_BITS: u8 = 30;

/// Options for Draco point-cloud encoding.
///
/// Construct with [`Default::default`] (kd-tree encoding with 12-bit quantization),
/// [`DracoEncodeOptions::builder`], or [`DracoEncodeOptions::lossless`]. Invalid settings
/// are unrepresentable: whatever options a caller holds are valid.
///
/// ```
/// use foxglove::draco::{DracoEncodeOptions, DracoMethod};
/// let kd_tree = DracoEncodeOptions::builder().quantization_bits(10).build()?;
/// let sequential = DracoEncodeOptions::builder()
///     .quantization_bits(10)
///     .method(DracoMethod::Sequential)
///     .build()?;
/// # Ok::<(), foxglove::draco::DracoEncodeError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DracoEncodeOptions {
    /// Invariant: `0` (lossless) or `1..=MAX_QUANTIZATION_BITS`, enforced by the
    /// constructors and [`DracoEncodeOptionsBuilder::build`].
    quantization_bits: u8,
    /// Invariant: [`DracoMethod::Sequential`] whenever `quantization_bits` is `0`, since
    /// kd-tree encoding requires quantization; enforced by the constructors.
    method: DracoMethod,
}

impl DracoEncodeOptions {
    /// Returns a builder for lossy options, starting from the defaults (kd-tree encoding
    /// with 12-bit quantization).
    pub fn builder() -> DracoEncodeOptionsBuilder {
        DracoEncodeOptionsBuilder::default()
    }

    /// Creates options that quantize positions to `bits` bits (lossy) with the default
    /// kd-tree encoding.
    #[deprecated(
        since = "0.28.0",
        note = "use DracoEncodeOptions::builder().quantization_bits(bits).build()"
    )]
    pub fn with_quantization_bits(bits: u8) -> Result<Self, DracoEncodeError> {
        Self::builder().quantization_bits(bits).build()
    }

    /// Creates options that encode positions as lossless float32, using the
    /// order-preserving sequential encoding (kd-tree encoding requires quantization).
    ///
    /// Lossless output provides no size reduction over the raw cloud, so on the
    /// remote-access path a channel configured with these options is delivered
    /// unmodified rather than compressed.
    pub fn lossless() -> Self {
        Self {
            quantization_bits: 0,
            method: DracoMethod::Sequential,
        }
    }

    /// Returns the configured quantization bits, or `0` for lossless encoding.
    pub fn quantization_bits(&self) -> u8 {
        self.quantization_bits
    }

    /// Returns the encoding method.
    pub fn method(&self) -> DracoMethod {
        self.method
    }

    /// Returns true if these options encode losslessly.
    pub fn is_lossless(&self) -> bool {
        self.quantization_bits == 0
    }
}

impl Default for DracoEncodeOptions {
    fn default() -> Self {
        Self {
            quantization_bits: 12,
            method: DracoMethod::KdTree,
        }
    }
}

/// Builder for lossy [`DracoEncodeOptions`], obtained from [`DracoEncodeOptions::builder`].
///
/// Settings default to kd-tree encoding with 12-bit quantization and are validated by
/// [`build`](Self::build). Lossless options are not built; use
/// [`DracoEncodeOptions::lossless`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DracoEncodeOptionsBuilder {
    quantization_bits: u8,
    method: DracoMethod,
}

impl Default for DracoEncodeOptionsBuilder {
    fn default() -> Self {
        let DracoEncodeOptions {
            quantization_bits,
            method,
        } = DracoEncodeOptions::default();
        Self {
            quantization_bits,
            method,
        }
    }
}

impl DracoEncodeOptionsBuilder {
    /// Sets the quantization bits for positions and float32 fields, between `1` and
    /// [`MAX_QUANTIZATION_BITS`] inclusive; anything else is rejected by
    /// [`build`](Self::build).
    #[must_use]
    pub fn quantization_bits(mut self, bits: u8) -> Self {
        self.quantization_bits = bits;
        self
    }

    /// Sets the encoding method.
    #[must_use]
    pub fn method(mut self, method: DracoMethod) -> Self {
        self.method = method;
        self
    }

    /// Validates the settings and builds the options.
    ///
    /// Quantization bits outside `1..=MAX_QUANTIZATION_BITS` are rejected with
    /// [`DracoEncodeError::InvalidQuantizationBits`]; for lossless encoding use
    /// [`DracoEncodeOptions::lossless`] instead of `0`.
    pub fn build(self) -> Result<DracoEncodeOptions, DracoEncodeError> {
        let Self {
            quantization_bits,
            method,
        } = self;
        if quantization_bits == 0 || quantization_bits > MAX_QUANTIZATION_BITS {
            return Err(DracoEncodeError::InvalidQuantizationBits {
                bits: quantization_bits,
            });
        }
        Ok(DracoEncodeOptions {
            quantization_bits,
            method,
        })
    }
}

/// An error during Draco point-cloud encoding.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DracoEncodeError {
    /// The requested quantization bits are outside `1..=MAX_QUANTIZATION_BITS`.
    #[error(
        "quantization_bits ({bits}) must be between 1 and {MAX_QUANTIZATION_BITS}; use \
         DracoEncodeOptions::lossless() for lossless encoding"
    )]
    InvalidQuantizationBits {
        /// The requested quantization bits.
        bits: u8,
    },
    /// The point cloud's `point_stride` is zero.
    #[error("point_stride is 0")]
    ZeroStride,
    /// The point cloud's data length is not a multiple of `point_stride`.
    #[error("data length {len} is not a multiple of point_stride {stride}")]
    MisalignedData {
        /// Length of the point cloud data in bytes.
        len: usize,
        /// The point stride in bytes.
        stride: usize,
    },
    /// The point cloud has fewer than two of the `x`, `y`, and `z` fields.
    #[error("point cloud has fewer than two of the x/y/z position fields")]
    MissingPositionFields,
    /// A field has an unsupported numeric type.
    #[error("field '{name}' has unsupported numeric type {numeric_type}")]
    UnsupportedFieldType {
        /// The field name.
        name: String,
        /// The unrecognized `PackedElementField` numeric type value.
        numeric_type: i32,
    },
    /// The point cloud has a float64 field, which the kd-tree encoder cannot encode.
    ///
    /// Emitted only for [`DracoMethod::KdTree`] with quantization requested (the options
    /// are not [lossless](DracoEncodeOptions::lossless)) on a non-empty cloud;
    /// [`DracoMethod::Sequential`] and lossless encoding copy float64 fields losslessly.
    /// The `x`/`y`/`z` position fields are exempt: they are narrowed
    /// into the float32 POSITION attribute and never become float64 attributes.
    #[error(
        "field '{name}' is float64, which the kd-tree encoder cannot quantize; use float32 \
         or integer fields, select DracoMethod::Sequential, or exclude this channel from \
         compression"
    )]
    UnquantizableField {
        /// The float64 field name.
        name: String,
    },
    /// A field extends past the end of the point stride.
    #[error("field '{name}' (offset {offset}, size {size}) exceeds stride {stride}")]
    FieldExceedsStride {
        /// The field name.
        name: String,
        /// The field's byte offset within a point.
        offset: usize,
        /// The field's size in bytes.
        size: usize,
        /// The point stride in bytes.
        stride: usize,
    },
    /// The Draco encoder failed.
    #[error("draco encode failed: {0}")]
    Encode(String),
}

/// foxglove `PackedElementField.NumericType` -> (Draco `DataType`, byte size).
fn numeric_type(t: i32) -> Option<(DataType, usize)> {
    Some(match t {
        1 => (DataType::Uint8, 1),
        2 => (DataType::Int8, 1),
        3 => (DataType::Uint16, 2),
        4 => (DataType::Int16, 2),
        5 => (DataType::Uint32, 4),
        6 => (DataType::Int32, 4),
        7 => (DataType::Float32, 4),
        8 => (DataType::Float64, 8),
        _ => return None,
    })
}

/// Read a single scalar at `bytes[off..]` of `dtype` as f32 (for the position attribute,
/// which the Foxglove Draco decoder requires to be float32).
fn read_as_f32(bytes: &[u8], off: usize, dtype: DataType) -> f32 {
    macro_rules! le {
        ($t:ty, $n:literal) => {
            <$t>::from_le_bytes(bytes[off..off + $n].try_into().unwrap())
        };
    }
    match dtype {
        DataType::Float32 => le!(f32, 4),
        DataType::Float64 => le!(f64, 8) as f32,
        DataType::Uint8 => bytes[off] as f32,
        DataType::Int8 => bytes[off] as i8 as f32,
        DataType::Uint16 => le!(u16, 2) as f32,
        DataType::Int16 => le!(i16, 2) as f32,
        DataType::Uint32 => le!(u32, 4) as f32,
        DataType::Int32 => le!(i32, 4) as f32,
        _ => 0.0,
    }
}

/// Encodes the packed point buffer of `cloud` into a Draco bitstream.
pub fn encode_draco(
    cloud: &PointCloud,
    options: &DracoEncodeOptions,
) -> Result<Vec<u8>, DracoEncodeError> {
    struct Field {
        offset: usize,
        dtype: DataType,
        size: usize,
    }

    let stride = cloud.point_stride as usize;
    if stride == 0 {
        return Err(DracoEncodeError::ZeroStride);
    }
    if !cloud.data.len().is_multiple_of(stride) {
        return Err(DracoEncodeError::MisalignedData {
            len: cloud.data.len(),
            stride,
        });
    }
    let num_points = cloud.data.len() / stride;

    // Resolve each field's Draco type/size and validate it fits in the stride, locating
    // the x/y/z position fields along the way.
    let mut fields = Vec::with_capacity(cloud.fields.len());
    let (mut xi, mut yi, mut zi) = (None, None, None);
    for (idx, f) in cloud.fields.iter().enumerate() {
        let (dtype, size) =
            numeric_type(f.r#type).ok_or_else(|| DracoEncodeError::UnsupportedFieldType {
                name: f.name.clone(),
                numeric_type: f.r#type,
            })?;
        let offset = f.offset as usize;
        if offset + size > stride {
            return Err(DracoEncodeError::FieldExceedsStride {
                name: f.name.clone(),
                offset,
                size,
                stride,
            });
        }
        match f.name.as_str() {
            "x" => xi = Some(idx),
            "y" => yi = Some(idx),
            "z" => zi = Some(idx),
            _ => {}
        }
        fields.push(Field {
            offset,
            dtype,
            size,
        });
    }

    // x/y/z become a single 3-component float32 POSITION attribute (required by the
    // Foxglove decoder). The schema requires at least two of the three; a missing axis
    // is padded with 0.0 (2D clouds).
    let present = usize::from(xi.is_some()) + usize::from(yi.is_some()) + usize::from(zi.is_some());
    if present < 2 {
        return Err(DracoEncodeError::MissingPositionFields);
    }

    // An empty cloud has no point range to quantize over; both encoders fail on zero
    // quantized points, and empty clouds are a legitimate "nothing detected this frame"
    // signal that must round-trip (as header-sized lossless output) rather than error.
    let quantization_bits = if num_points == 0 {
        0
    } else {
        options.quantization_bits
    };

    // kd-tree encoding requires quantization, so an empty cloud (quantization disabled
    // above) is encoded sequentially whatever the options say; the options' own
    // invariant already forces sequential for lossless settings.
    let method = if quantization_bits == 0 {
        DracoMethod::Sequential
    } else {
        options.method
    };

    // The kd-tree encoder doesn't support float64 attributes, so quantized kd-tree
    // encoding of a float64 field is an error: the caller should select sequential
    // encoding (which copies float64 fields losslessly), use float32 or integer fields,
    // or skip compression. Falling back to sequential silently would change point order
    // and output size behind the caller's back. The x/y/z fields are exempt because
    // they are narrowed into the float32 POSITION attribute and never become float64
    // attributes.
    if method == DracoMethod::KdTree {
        for (idx, field) in fields.iter().enumerate() {
            if field.dtype == DataType::Float64
                && Some(idx) != xi
                && Some(idx) != yi
                && Some(idx) != zi
            {
                return Err(DracoEncodeError::UnquantizableField {
                    name: cloud.fields[idx].name.clone(),
                });
            }
        }
    }

    let mut draco_cloud = DracoCloud::new();
    draco_cloud.set_num_points(num_points);

    // POSITION attribute (float32 x/y/z).
    let mut pos = PointAttribute::new();
    pos.init(
        GeometryAttributeType::Position,
        3,
        DataType::Float32,
        false,
        num_points,
    );
    {
        let dst = pos.buffer_mut().data_mut();
        // A missing axis (`None`) is padded with 0.0.
        let coords = [xi, yi, zi].map(|i| i.map(|i| (fields[i].offset, fields[i].dtype)));
        for p in 0..num_points {
            let base = p * stride;
            for (c, coord) in coords.iter().enumerate() {
                let v = match *coord {
                    Some((off, dt)) => read_as_f32(&cloud.data, base + off, dt),
                    None => 0.0,
                };
                let o = (p * 3 + c) * 4;
                dst[o..o + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    draco_cloud.add_attribute(pos);

    // Carry every remaining field (intensity, rgb, ring, ...) through compression.
    // Draco stores data column-major, so each field becomes its own attribute: a
    // single-component column of the field's values in their native type, copied raw
    // out of the packed rows. GENERIC is Draco's type for data it attaches no meaning
    // to (as opposed to POSITION), and generic attributes are anonymous in the
    // bitstream, so each field's name rides along as a per-attribute "name" metadata
    // entry; the app's decoder reads it to rebuild the named fields (e.g. to color by
    // intensity). `add_attribute` assigns unique ids sequentially, overwriting any id
    // set beforehand, so the metadata must be keyed by the id it returns.
    for (idx, field) in fields.iter().enumerate() {
        if Some(idx) == xi || Some(idx) == yi || Some(idx) == zi {
            continue;
        }
        let mut attr = PointAttribute::new();
        attr.init(
            GeometryAttributeType::Generic,
            1,
            field.dtype,
            false,
            num_points,
        );
        let dst = attr.buffer_mut().data_mut();
        let sz = field.size;
        for p in 0..num_points {
            let s = p * stride + field.offset;
            dst[p * sz..p * sz + sz].copy_from_slice(&cloud.data[s..s + sz]);
        }
        let attr_id = draco_cloud.add_attribute(attr);

        let name = &cloud.fields[idx].name;
        let mut attr_metadata = Metadata::new();
        // `set_string` rejects empty values; a nameless field simply gets no metadata.
        if attr_metadata.set_string("name", name).is_ok() {
            draco_cloud
                .metadata_or_insert()
                .set_attribute_metadata(attr_id as u32, attr_metadata);
        }
    }

    let mut encoder_options = EncoderOptions::new();
    encoder_options.set_encoding_method(method.code());
    if quantization_bits > 0 {
        // A global setting applies to every attribute without its own, so positions and
        // extra float32 fields are quantized alike under both methods: the kd-tree
        // encoder fails on an unquantized float32 attribute, and the sequential encoder
        // quantizes only float32 attributes, copying integer and float64 attributes
        // losslessly whatever the setting.
        encoder_options.set_global_int("quantization_bits", i32::from(quantization_bits));
    }

    let mut encoder = PointCloudEncoder::new();
    encoder.set_point_cloud(draco_cloud);
    let mut buffer = EncoderBuffer::new();
    encoder
        .encode(&encoder_options, &mut buffer)
        .map_err(|e| DracoEncodeError::Encode(e.to_string()))?;
    Ok(buffer.data().to_vec())
}

