//! Merkle proof verification utilities.

use solana_keccak_hasher as keccak;

/// Verifies that a leaf node is part of a merkle tree given the root and proof.
pub fn verify(proof: Vec<[u8; 32]>, root: [u8; 32], leaf: [u8; 32]) -> bool {
    let mut computed_hash = leaf;
    for proof_element in proof.into_iter() {
        if computed_hash <= proof_element {
            // Hash(current computed hash + current element of the proof)
            computed_hash = keccak::hashv(&[&computed_hash, &proof_element]).to_bytes();
        } else {
            // Hash(current element of the proof + current computed hash)
            computed_hash = keccak::hashv(&[&proof_element, &computed_hash]).to_bytes();
        }
    }
    computed_hash == root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_verify_valid_proof() {
        // Simple test with a 2-leaf tree
        let leaf1 = keccak::hash(b"leaf1").to_bytes();
        let leaf2 = keccak::hash(b"leaf2").to_bytes();

        // Compute root
        let root = if leaf1 <= leaf2 {
            keccak::hashv(&[&leaf1, &leaf2]).to_bytes()
        } else {
            keccak::hashv(&[&leaf2, &leaf1]).to_bytes()
        };

        // Verify leaf1 with proof [leaf2]
        assert!(verify(vec![leaf2], root, leaf1));

        // Verify leaf2 with proof [leaf1]
        assert!(verify(vec![leaf1], root, leaf2));
    }

    #[test]
    fn test_verify_invalid_proof() {
        let leaf1 = keccak::hash(b"leaf1").to_bytes();
        let leaf2 = keccak::hash(b"leaf2").to_bytes();
        let wrong_leaf = keccak::hash(b"wrong").to_bytes();

        let root = if leaf1 <= leaf2 {
            keccak::hashv(&[&leaf1, &leaf2]).to_bytes()
        } else {
            keccak::hashv(&[&leaf2, &leaf1]).to_bytes()
        };

        // Should fail with wrong leaf
        assert!(!verify(vec![leaf2], root, wrong_leaf));
    }
}
