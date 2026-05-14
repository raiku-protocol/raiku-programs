/**
 * Keccak-256 MerkleTree utility matching on-chain verification in
 * programs/tip-distribution/src/merkle_proof.rs
 *
 * Key differences from Jito's SHA-256 implementation:
 * - Hash Algorithm: Keccak-256 (not SHA-256)
 * - Leaf: keccak(pubkey || amount_le) - single hash, NO prefix
 * - Internal Nodes: keccak(sorted(a, b)) - NO prefix, smaller bytes first
 */

import { keccak_256 } from "@noble/hashes/sha3";
import { PublicKey } from "@solana/web3.js";
import { BN } from "bn.js";

export interface TreeNode {
  claimant: PublicKey;
  amount: BN;
}

/**
 * Construct a leaf hash matching the on-chain implementation:
 * `solana_keccak_hasher::hashv(&[&claimant.to_bytes(), &amount.to_le_bytes()]).0`
 */
export function computeLeaf(claimant: PublicKey, amount: BN): Uint8Array {
  const pubkeyBytes = claimant.toBytes(); // 32 bytes
  const amountBytes = amount.toArrayLike(Buffer, "le", 8); // 8 bytes little-endian

  return keccak_256(Buffer.concat([pubkeyBytes, amountBytes]));
}

/**
 * Hash two nodes together, sorting them first (smaller bytes first).
 * Matches on-chain verification:
 * ```
 * if computed_hash <= proof_element {
 *     computed_hash = keccak::hashv(&[&computed_hash, &proof_element]).0;
 * } else {
 *     computed_hash = keccak::hashv(&[&proof_element, &computed_hash]).0;
 * }
 * ```
 */
function hashPair(a: Uint8Array, b: Uint8Array): Uint8Array {
  const comparison = Buffer.compare(Buffer.from(a), Buffer.from(b));
  if (comparison <= 0) {
    // a <= b
    return keccak_256(Buffer.concat([Buffer.from(a), Buffer.from(b)]));
  } else {
    // a > b
    return keccak_256(Buffer.concat([Buffer.from(b), Buffer.from(a)]));
  }
}

export class KeccakMerkleTree {
  private leaves: Uint8Array[];
  private layers: Uint8Array[][];

  constructor(entries: TreeNode[]) {
    if (entries.length === 0) {
      throw new Error("Cannot create merkle tree with no entries");
    }

    // Compute leaf hashes
    this.leaves = entries.map((entry) => computeLeaf(entry.claimant, entry.amount));

    // Build layers from bottom up
    this.layers = [this.leaves.slice()];

    let currentLayer = this.leaves.slice();
    while (currentLayer.length > 1) {
      const nextLayer: Uint8Array[] = [];

      for (let i = 0; i < currentLayer.length; i += 2) {
        if (i + 1 < currentLayer.length) {
          // Has a sibling
          nextLayer.push(hashPair(currentLayer[i], currentLayer[i + 1]));
        } else {
          // Odd node, promote to next level
          nextLayer.push(currentLayer[i]);
        }
      }

      this.layers.push(nextLayer);
      currentLayer = nextLayer;
    }
  }

  /**
   * Get the merkle root as a 32-byte array.
   */
  getRoot(): Uint8Array {
    return this.layers[this.layers.length - 1][0];
  }

  /**
   * Get the proof for a leaf at the given index.
   * Returns array of 32-byte sibling hashes.
   */
  getProof(index: number): Uint8Array[] {
    if (index < 0 || index >= this.leaves.length) {
      throw new Error(`Index ${index} out of bounds for tree with ${this.leaves.length} leaves`);
    }

    const proof: Uint8Array[] = [];
    let currentIndex = index;

    for (let i = 0; i < this.layers.length - 1; i++) {
      const layer = this.layers[i];
      const siblingIndex = currentIndex ^ 1; // XOR with 1 to get sibling

      if (siblingIndex < layer.length) {
        proof.push(layer[siblingIndex]);
      }

      currentIndex = Math.floor(currentIndex / 2);
    }

    return proof;
  }

  /**
   * Verify that a proof is valid for the given leaf and root.
   */
  verifyProof(index: number, proof: Uint8Array[], root: Uint8Array): boolean {
    if (index < 0 || index >= this.leaves.length) {
      return false;
    }

    let computedHash = this.leaves[index];

    for (const proofElement of proof) {
      computedHash = hashPair(computedHash, proofElement);
    }

    return Buffer.compare(Buffer.from(computedHash), Buffer.from(root)) === 0;
  }

  /**
   * Static method to verify a claim given the leaf components.
   * Useful for verifying without needing the full tree.
   */
  static verifyClaim(
    claimant: PublicKey,
    amount: BN,
    proof: Uint8Array[],
    root: Uint8Array
  ): boolean {
    let computedHash = computeLeaf(claimant, amount);

    for (const proofElement of proof) {
      computedHash = hashPair(computedHash, proofElement);
    }

    return Buffer.compare(Buffer.from(computedHash), Buffer.from(root)) === 0;
  }

  /**
   * Convert proof to format expected by Anchor program (number[][] -> [u8; 32][]).
   */
  static proofToNumbers(proof: Uint8Array[]): number[][] {
    return proof.map((p) => Array.from(p));
  }

  /**
   * Get the leaf hash at the given index.
   */
  getLeaf(index: number): Uint8Array {
    return this.leaves[index];
  }

  /**
   * Get the number of leaves in the tree.
   */
  get length(): number {
    return this.leaves.length;
  }
}
