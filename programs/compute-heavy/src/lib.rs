use anchor_lang::prelude::*;

declare_id!("FM8CjRe2NgPUcF7z9CdfhM6XuZCfTgZutnfoUSp6da3a");

#[program]
pub mod compute_heavy {
    use super::*;

    pub fn process_instruction(_ctx: Context<ComputeHeavy>) -> Result<()> {
        msg!("Starting compute-heavy operation...");

        let mut accumulator: u64 = 0;
        let mut hash_result = [0u8; 32];

        // Initial hashing rounds
        for i in 0..40 {
            let data = [
                (i & 0xFF) as u8,
                ((i >> 8) & 0xFF) as u8,
                ((i >> 16) & 0xFF) as u8,
                ((i >> 24) & 0xFF) as u8,
                accumulator as u8,
                (accumulator >> 8) as u8,
                (accumulator >> 16) as u8,
                (accumulator >> 24) as u8,
            ];

            hash_result = solana_sha256_hasher::hash(&data).to_bytes();
            accumulator = accumulator.wrapping_add(hash_result[0] as u64);
            accumulator = accumulator.wrapping_add(hash_result[31] as u64);
        }

        // Nested arithmetic operations
        for i in 0..200 {
            for j in 0..150 {
                let temp = (i as u64).wrapping_mul(j as u64).wrapping_add(accumulator);
                accumulator = accumulator.wrapping_add(temp % 997);

                if temp % 7 == 0 {
                    accumulator = accumulator.wrapping_mul(3);
                }
                if temp % 11 == 0 {
                    accumulator = accumulator.wrapping_sub(5);
                }
            }
        }

        // Extended hashing with accumulator
        for i in 0..500 {
            let extended_data = [
                hash_result[0],
                hash_result[1],
                hash_result[2],
                hash_result[3],
                (i & 0xFF) as u8,
                ((i >> 8) & 0xFF) as u8,
                (accumulator as u8),
                ((accumulator >> 8) as u8),
                ((accumulator >> 16) as u8),
                ((accumulator >> 24) as u8),
            ];

            hash_result = solana_sha256_hasher::hash(&extended_data).to_bytes();
            accumulator = accumulator.wrapping_add(hash_result[15] as u64);
        }

        // Intensive nested computations
        for i in 0..300 {
            let mut temp_sum: u64 = 0;
            for j in 0..80 {
                temp_sum = temp_sum.wrapping_add((i * j) as u64);
                temp_sum = temp_sum.wrapping_mul(accumulator | 1);
                temp_sum = temp_sum.wrapping_shr(3);
                accumulator = accumulator.wrapping_add(temp_sum);
            }
        }

        // Final hashing rounds
        for _ in 0..350 {
            let final_data = [
                accumulator as u8,
                (accumulator >> 8) as u8,
                (accumulator >> 16) as u8,
                (accumulator >> 24) as u8,
                (accumulator >> 32) as u8,
                (accumulator >> 40) as u8,
                (accumulator >> 48) as u8,
                (accumulator >> 56) as u8,
            ];

            hash_result = solana_sha256_hasher::hash(&final_data).to_bytes();
            accumulator = accumulator.wrapping_add(hash_result[0] as u64);
        }

        msg!("Compute-heavy operation completed. Result: {}", accumulator);
        msg!("Final hash: {:?}", &hash_result[..8]);

        Ok(())
    }
}

#[derive(Accounts)]
pub struct ComputeHeavy {}
