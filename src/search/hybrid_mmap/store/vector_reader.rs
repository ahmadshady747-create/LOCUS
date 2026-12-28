//! Zero-Heap Vector Reader & Mmap Direct Byte Slicer.
//!
//! Provides ultra-low latency direct memory access, float slice projections,
//! and zero-heap dot-product calculations in 100% safe Rust.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::Read;

use crate::search::hybrid_mmap::store::types::{
    ChunkId, MmapStoreConfig, VectorDimension, VectorHeader, VectorId, VectorRecord,
    VectorStoreError,
};
use crate::wal::log::crc32c;

pub struct MmapVectorReader {
    header: VectorHeader,
    raw_data: Vec<u8>,
}

impl MmapVectorReader {
    /// Opens a vector store from an existing binary index file.
    pub fn open(config: MmapStoreConfig) -> Result<Self, VectorStoreError> {
        let mut file = File::open(&config.index_path)
            .map_err(|e| VectorStoreError::IoError(format!("Failed to open index file: {}", e)))?;

        let mut raw_data = Vec::new();
        file.read_to_end(&mut raw_data)
            .map_err(|e| VectorStoreError::IoError(format!("Failed to read index file: {}", e)))?;

        Self::open_from_bytes(raw_data)
    }

    /// Initializes a vector reader directly from an in-memory byte buffer.
    pub fn open_from_bytes(raw_data: Vec<u8>) -> Result<Self, VectorStoreError> {
        if raw_data.len() < VectorHeader::HEADER_SIZE {
            return Err(VectorStoreError::CorruptedHeader(
                "Data size is smaller than primary header size".to_string(),
            ));
        }

        let mut magic = [0u8; 4];
        magic.copy_from_slice(&raw_data[0..4]);
        if magic != VectorHeader::MAGIC_BYTES {
            return Err(VectorStoreError::InvalidMagic(magic));
        }

        let version = u16::from_le_bytes([raw_data[4], raw_data[5]]);
        if version != VectorHeader::CURRENT_VERSION {
            return Err(VectorStoreError::UnsupportedVersion(version));
        }

        let dim_num = u16::from_le_bytes([raw_data[6], raw_data[7]]);
        let total_count = u64::from_le_bytes(raw_data[8..16].try_into().unwrap_or([0; 8]));
        let stride = u32::from_le_bytes(raw_data[16..20].try_into().unwrap_or([0; 4]));

        let header = VectorHeader {
            magic,
            version,
            dimension: VectorDimension(dim_num),
            total_vectors_count: total_count,
            stride_bytes: stride,
        };

        let min_stride = header.dimension.record_stride_bytes();
        if (stride as usize) < min_stride {
            return Err(VectorStoreError::CorruptedHeader(format!(
                "Record stride {} is smaller than minimum required {} bytes for {}D vectors",
                stride, min_stride, dim_num
            )));
        }

        Ok(Self { header, raw_data })
    }

    /// Computes the validated byte offset and slice for record `index`.
    fn frame_slice(&self, index: u64) -> Result<(usize, usize, &[u8]), VectorStoreError> {
        if index >= self.header.total_vectors_count {
            return Err(VectorStoreError::IndexOutOfBounds {
                index,
                total: self.header.total_vectors_count,
            });
        }

        let stride = self.header.stride_bytes as usize;
        let payload_len = stride.checked_sub(4).filter(|&p| p >= 26).ok_or_else(|| {
            VectorStoreError::CorruptedHeader(format!("Invalid record stride {} bytes", stride))
        })?;

        let idx_usize = usize::try_from(index).map_err(|_| VectorStoreError::IndexOutOfBounds {
            index,
            total: self.header.total_vectors_count,
        })?;
        let offset = idx_usize
            .checked_mul(stride)
            .and_then(|rel| VectorHeader::HEADER_SIZE.checked_add(rel))
            .ok_or(VectorStoreError::IndexOutOfBounds {
                index,
                total: self.header.total_vectors_count,
            })?;
        let end = offset
            .checked_add(stride)
            .ok_or(VectorStoreError::TornRecordDetected {
                offset: offset as u64,
                expected_bytes: stride,
                available_bytes: self.raw_data.len().saturating_sub(offset),
            })?;

        if end > self.raw_data.len() {
            return Err(VectorStoreError::TornRecordDetected {
                offset: offset as u64,
                expected_bytes: stride,
                available_bytes: self.raw_data.len().saturating_sub(offset),
            });
        }

        Ok((offset, payload_len, &self.raw_data[offset..end]))
    }

    /// Reads and verifies a complete vector record by index.
    pub fn read_vector_by_index(&self, index: u64) -> Result<VectorRecord, VectorStoreError> {
        let (_offset, payload_len, frame_bytes) = self.frame_slice(index)?;
        let stride = frame_bytes.len();

        // 1. Verify CRC32-C Checksum
        let mut crc_bytes = [0u8; 4];
        crc_bytes.copy_from_slice(&frame_bytes[payload_len..stride]);
        let expected_checksum = u32::from_le_bytes(crc_bytes);

        let computed_checksum = crc32c(&frame_bytes[..payload_len]);
        let vector_id = VectorId::from_raw(u64::from_le_bytes(
            frame_bytes[0..8].try_into().unwrap_or([0; 8]),
        ));

        if computed_checksum != expected_checksum {
            return Err(VectorStoreError::ChecksumMismatch {
                vector_id,
                expected: expected_checksum,
                calculated: computed_checksum,
            });
        }

        // 2. Decode Fields
        let symbol_id = u64::from_le_bytes(frame_bytes[8..16].try_into().unwrap_or([0; 8]));
        let chunk_id = ChunkId::from_raw(u64::from_le_bytes(
            frame_bytes[16..24].try_into().unwrap_or([0; 8]),
        ));
        let dim = u16::from_le_bytes([frame_bytes[24], frame_bytes[25]]) as usize;
        if dim != self.header.dimension.0 as usize {
            return Err(VectorStoreError::DimensionMismatch {
                expected: self.header.dimension.0,
                found: dim as u16,
            });
        }
        let float_end = dim
            .checked_mul(4)
            .and_then(|b| 26usize.checked_add(b))
            .filter(|&e| e <= payload_len)
            .ok_or_else(|| {
                VectorStoreError::CorruptedHeader(format!(
                    "Record dimension {} exceeds payload size {} bytes",
                    dim, payload_len
                ))
            })?;

        // 3. Decode Floats
        let float_bytes = &frame_bytes[26..float_end];
        let mut embedding = Vec::with_capacity(dim);
        let (float_chunks, _) = float_bytes.as_chunks::<4>();
        for &chunk in float_chunks {
            let float_val = f32::from_le_bytes(chunk);
            embedding.push(float_val);
        }

        Ok(VectorRecord {
            vector_id,
            symbol_id,
            chunk_id,
            embedding,
            checksum: expected_checksum,
        })
    }

    /// Returns a direct zero-heap byte slice reference to the raw float embedding data.
    pub fn read_embedding_slice(&self, index: u64) -> Result<&[u8], VectorStoreError> {
        let (offset, payload_len, frame_bytes) = self.frame_slice(index)?;
        let stride = frame_bytes.len();

        // Checksum verification
        let mut crc_bytes = [0u8; 4];
        crc_bytes.copy_from_slice(&frame_bytes[payload_len..stride]);
        let expected_checksum = u32::from_le_bytes(crc_bytes);

        let computed_checksum = crc32c(&frame_bytes[..payload_len]);
        if computed_checksum != expected_checksum {
            let vector_id = VectorId::from_raw(u64::from_le_bytes(
                frame_bytes[0..8].try_into().unwrap_or([0; 8]),
            ));
            return Err(VectorStoreError::ChecksumMismatch {
                vector_id,
                expected: expected_checksum,
                calculated: computed_checksum,
            });
        }

        let dim = self.header.dimension.0 as usize;
        let float_len = dim.checked_mul(4).ok_or_else(|| {
            VectorStoreError::CorruptedHeader("Header dimension overflows byte length".to_string())
        })?;
        let rel_end = 26usize
            .checked_add(float_len)
            .filter(|&e| e <= payload_len)
            .ok_or_else(|| {
                VectorStoreError::CorruptedHeader(format!(
                    "Header dimension {} exceeds payload size {} bytes",
                    dim, payload_len
                ))
            })?;
        let float_start = offset + 26;
        let float_end = offset + rel_end;

        Ok(&self.raw_data[float_start..float_end])
    }

    /// Computes dot product between two stored vectors directly without allocating any `Vec<f32>`.
    pub fn dot_product_direct(&self, index_a: u64, index_b: u64) -> Result<f32, VectorStoreError> {
        let slice_a = self.read_embedding_slice(index_a)?;
        let slice_b = self.read_embedding_slice(index_b)?;

        let mut dot = 0.0f32;
        let (chunks_a, _) = slice_a.as_chunks::<4>();
        let (chunks_b, _) = slice_b.as_chunks::<4>();

        for (&ca, &cb) in chunks_a.iter().zip(chunks_b.iter()) {
            let fa = f32::from_le_bytes(ca);
            let fb = f32::from_le_bytes(cb);
            dot += fa * fb;
        }

        Ok(dot)
    }

    pub fn total_vectors(&self) -> u64 {
        self.header.total_vectors_count
    }

    pub fn dimension(&self) -> VectorDimension {
        self.header.dimension
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_header(dim: u16, total: u64, stride: u32) -> Vec<u8> {
        let mut buf = Vec::with_capacity(VectorHeader::HEADER_SIZE);
        buf.extend_from_slice(&VectorHeader::MAGIC_BYTES);
        buf.extend_from_slice(&VectorHeader::CURRENT_VERSION.to_le_bytes());
        buf.extend_from_slice(&dim.to_le_bytes());
        buf.extend_from_slice(&total.to_le_bytes());
        buf.extend_from_slice(&stride.to_le_bytes());
        buf
    }

    #[test]
    fn test_open_rejects_undersized_stride() {
        for bad_stride in [0u32, 3, 4, 10, 29, 45] {
            let buf = make_header(4, 1, bad_stride);
            let res = MmapVectorReader::open_from_bytes(buf);
            assert!(
                matches!(res, Err(VectorStoreError::CorruptedHeader(_))),
                "Expected CorruptedHeader for stride {}, got {:?}",
                bad_stride,
                res.err()
            );
        }
    }

    #[test]
    fn test_read_rejects_index_offset_overflow_and_truncation() {
        let dim = 4u16;
        let stride = VectorDimension(dim).record_stride_bytes() as u32;
        let buf = make_header(dim, u64::MAX, stride);
        let reader = MmapVectorReader::open_from_bytes(buf).expect("valid header");

        let res_overflow = reader.read_vector_by_index(u64::MAX - 1);
        assert!(matches!(
            res_overflow,
            Err(VectorStoreError::IndexOutOfBounds { .. }
                | VectorStoreError::TornRecordDetected { .. })
        ));

        let res_torn = reader.read_embedding_slice(0);
        assert!(matches!(
            res_torn,
            Err(VectorStoreError::TornRecordDetected { .. })
        ));
    }

    #[test]
    fn test_read_rejects_crafted_record_dim_mismatch_with_valid_crc() {
        let dim = 4u16;
        let stride = VectorDimension(dim).record_stride_bytes();
        let mut buf = make_header(dim, 1, stride as u32);
        let mut frame = vec![0u8; stride - 4];
        // Write inflated per-record dim = 1000 while header dim = 4
        frame[24..26].copy_from_slice(&1000u16.to_le_bytes());
        let crc = crc32c(&frame);
        buf.extend_from_slice(&frame);
        buf.extend_from_slice(&crc.to_le_bytes());

        let reader = MmapVectorReader::open_from_bytes(buf).expect("valid header");
        let res = reader.read_vector_by_index(0);
        assert!(matches!(
            res,
            Err(VectorStoreError::DimensionMismatch {
                expected: 4,
                found: 1000
            })
        ));
    }
}
