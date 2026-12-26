//! Element types of tensors and their sizes, shared by the model format plugins.

/// A ggml type: its name, and how many bytes a block of how many elements takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ggml {
    pub name: &'static str,
    pub elements: u64,
    pub bytes: u64,
}

/// The type with this number in a GGUF file. Sizes are the ones ggml asserts for its block structs (Q8_1 is
/// 36 bytes there; gguf-py says 40). Numbers ggml removed or has not given out are `None`.
pub fn ggml(id: u64) -> Option<Ggml> {
    let (name, elements, bytes) = match id {
        0 => ("F32", 1, 4),
        1 => ("F16", 1, 2),
        2 => ("Q4_0", 32, 18),
        3 => ("Q4_1", 32, 20),
        6 => ("Q5_0", 32, 22),
        7 => ("Q5_1", 32, 24),
        8 => ("Q8_0", 32, 34),
        9 => ("Q8_1", 32, 36),
        10 => ("Q2_K", 256, 84),
        11 => ("Q3_K", 256, 110),
        12 => ("Q4_K", 256, 144),
        13 => ("Q5_K", 256, 176),
        14 => ("Q6_K", 256, 210),
        15 => ("Q8_K", 256, 292),
        16 => ("IQ2_XXS", 256, 66),
        17 => ("IQ2_XS", 256, 74),
        18 => ("IQ3_XXS", 256, 98),
        19 => ("IQ1_S", 256, 50),
        20 => ("IQ4_NL", 32, 18),
        21 => ("IQ3_S", 256, 110),
        22 => ("IQ2_S", 256, 82),
        23 => ("IQ4_XS", 256, 136),
        24 => ("I8", 1, 1),
        25 => ("I16", 1, 2),
        26 => ("I32", 1, 4),
        27 => ("I64", 1, 8),
        28 => ("F64", 1, 8),
        29 => ("IQ1_M", 256, 56),
        30 => ("BF16", 1, 2),
        34 => ("TQ1_0", 256, 54),
        35 => ("TQ2_0", 256, 66),
        39 => ("MXFP4", 32, 17),
        40 => ("NVFP4", 64, 36),
        41 => ("Q1_0", 128, 18),
        42 => ("Q2_0", 64, 18),
        43 => ("F8_E4M3", 1, 1),
        _ => return None,
    };
    Some(Ggml { name, elements, bytes })
}

/// The bits of an element of a dtype safetensors names.
pub fn safetensors_bits(name: &[u8]) -> Option<u64> {
    Some(match name {
        b"BOOL" | b"U8" | b"I8" | b"F8_E4M3" | b"F8_E5M2" | b"F8_E8M0" | b"F8_E4M3FNUZ" | b"F8_E5M2FNUZ" => 8,
        b"U16" | b"I16" | b"F16" | b"BF16" => 16,
        b"U32" | b"I32" | b"F32" => 32,
        b"U64" | b"I64" | b"F64" | b"C64" => 64,
        b"F4" => 4,
        b"F6_E2M3" | b"F6_E3M2" => 6,
        _ => return None,
    })
}

/// The name of the numpy type of `kind` and `width` (`f4` is `F32`), without its byte order.
pub fn numpy(kind: u8, width: u64) -> Option<&'static str> {
    Some(match (kind, width) {
        (b'b', 1) => "BOOL",
        (b'i', 1) => "I8",
        (b'i', 2) => "I16",
        (b'i', 4) => "I32",
        (b'i', 8) => "I64",
        (b'u', 1) => "U8",
        (b'u', 2) => "U16",
        (b'u', 4) => "U32",
        (b'u', 8) => "U64",
        (b'f', 2) => "F16",
        (b'f', 4) => "F32",
        (b'f', 8) => "F64",
        (b'c', 8) => "C64",
        (b'c', 16) => "C128",
        _ => return None,
    })
}

/// The type numpy or ml_dtypes calls by this name (`float32`, `bfloat16`), and the bits of an element in memory.
pub fn named(name: &[u8]) -> Option<(&'static str, u64)> {
    Some(match name {
        b"bool" => ("BOOL", 8),
        b"int8" => ("I8", 8),
        b"int16" => ("I16", 16),
        b"int32" => ("I32", 32),
        b"int64" => ("I64", 64),
        b"uint8" => ("U8", 8),
        b"uint16" => ("U16", 16),
        b"uint32" => ("U32", 32),
        b"uint64" => ("U64", 64),
        b"float16" => ("F16", 16),
        b"bfloat16" => ("BF16", 16),
        b"float32" => ("F32", 32),
        b"float64" => ("F64", 64),
        b"complex64" => ("C64", 64),
        b"complex128" => ("C128", 128),
        b"float8_e4m3fn" => ("F8_E4M3", 8),
        b"float8_e5m2" => ("F8_E5M2", 8),
        b"float8_e4m3fnuz" => ("F8_E4M3FNUZ", 8),
        b"float8_e5m2fnuz" => ("F8_E5M2FNUZ", 8),
        _ => return None,
    })
}

/// The type with this number in an ONNX `TensorProto`: the name safetensors has for it, or one made the same way,
/// and the bits of an element (0 for text, which has no fixed size).
pub fn onnx(id: u64) -> Option<(&'static str, u64)> {
    Some(match id {
        1 => ("F32", 32),
        2 => ("U8", 8),
        3 => ("I8", 8),
        4 => ("U16", 16),
        5 => ("I16", 16),
        6 => ("I32", 32),
        7 => ("I64", 64),
        8 => ("STRING", 0),
        9 => ("BOOL", 8),
        10 => ("F16", 16),
        11 => ("F64", 64),
        12 => ("U32", 32),
        13 => ("U64", 64),
        14 => ("C64", 64),
        15 => ("C128", 128),
        16 => ("BF16", 16),
        17 => ("F8_E4M3", 8),
        18 => ("F8_E4M3FNUZ", 8),
        19 => ("F8_E5M2", 8),
        20 => ("F8_E5M2FNUZ", 8),
        21 => ("U4", 4),
        22 => ("I4", 4),
        23 => ("F4", 4),
        24 => ("F8_E8M0", 8),
        25 => ("U2", 2),
        26 => ("I2", 2),
        27 => ("F6_E2M3", 6),
        28 => ("F6_E3M2", 6),
        _ => return None,
    })
}

/// The type with this number in a TFLite file, as [`onnx`] gives it.
pub fn tflite(id: u64) -> Option<(&'static str, u64)> {
    Some(match id {
        0 => ("F32", 32),
        1 => ("F16", 16),
        2 => ("I32", 32),
        3 => ("U8", 8),
        4 => ("I64", 64),
        5 => ("STRING", 0),
        6 => ("BOOL", 8),
        7 => ("I16", 16),
        8 => ("C64", 64),
        9 => ("I8", 8),
        10 => ("F64", 64),
        11 => ("C128", 128),
        12 => ("U64", 64),
        13 => ("RESOURCE", 0),
        14 => ("VARIANT", 0),
        15 => ("U32", 32),
        16 => ("U16", 16),
        17 => ("I4", 4),
        18 => ("BF16", 16),
        19 => ("I2", 2),
        20 => ("U4", 4),
        21 => ("F8_E4M3", 8),
        22 => ("F8_E5M2", 8),
        _ => return None,
    })
}

/// The type with this number in a Circle file: that of [`tflite`], or one below zero. Those that GGML has are blocks: the bytes of a
/// block are the second number, and the third is the elements it has (else 1).
pub fn circle(id: i8) -> Option<(&'static str, u64, u64)> {
    Some(match id {
        -1 => ("U4", 4, 1),
        -2 => ("Q4_0", 18 * 8, 32),
        -3 => ("Q4_1", 20 * 8, 32),
        -4 => ("Q8_0", 34 * 8, 32),
        -5 => ("Q8_1", 36 * 8, 32),
        // The four at the end are of a later TFLite than the one Circle has.
        0..19 => return tflite(id as u64).map(|(name, bits)| (name, bits, 1)),
        _ => return None,
    })
}

/// The type with this number in Paddle's `VarType.Type`, as [`onnx`] gives it. The numbers between are kinds of variables.
pub fn paddle(id: u64) -> Option<(&'static str, u64)> {
    Some(match id {
        0 => ("BOOL", 8),
        1 => ("I16", 16),
        2 => ("I32", 32),
        3 => ("I64", 64),
        4 => ("F16", 16),
        5 => ("F32", 32),
        6 => ("F64", 64),
        19 => ("U64", 64),
        20 => ("U8", 8),
        21 => ("I8", 8),
        22 => ("BF16", 16),
        23 => ("C64", 64),
        24 => ("C128", 128),
        32 => ("F8_E4M3", 8),
        33 => ("F8_E5M2", 8),
        36 => ("U16", 16),
        37 => ("U32", 32),
        38 => ("U64", 64),
        _ => return None,
    })
}

/// The type with this number in a TensorFlow `DataType`, as [`onnx`] gives it. The quantized types have the name of the
/// integers they are stored as.
pub fn tensorflow(id: u64) -> Option<(&'static str, u64)> {
    Some(match id {
        1 => ("F32", 32),
        2 => ("F64", 64),
        3 | 13 => ("I32", 32),
        4 | 12 => ("U8", 8),
        5 | 15 => ("I16", 16),
        6 | 11 => ("I8", 8),
        7 => ("STRING", 0),
        8 => ("C64", 64),
        9 => ("I64", 64),
        10 => ("BOOL", 8),
        14 => ("BF16", 16),
        16 | 17 => ("U16", 16),
        18 => ("C128", 128),
        19 => ("F16", 16),
        20 => ("RESOURCE", 0),
        21 => ("VARIANT", 0),
        22 => ("U32", 32),
        23 => ("U64", 64),
        24 => ("F8_E5M2", 8),
        25 => ("F8_E4M3", 8),
        26 => ("F8_E4M3FNUZ", 8),
        27 => ("F8_E4M3B11FNUZ", 8),
        28 => ("F8_E5M2FNUZ", 8),
        // TensorFlow keeps one of these in each byte.
        29 => ("I4", 8),
        30 => ("U4", 8),
        31 => ("I2", 8),
        32 => ("U2", 8),
        _ => return None,
    })
}
