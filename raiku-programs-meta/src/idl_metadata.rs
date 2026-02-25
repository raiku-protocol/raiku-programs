#![allow(non_snake_case)]
pub mod escrow_contract {
    pub const PROGRAM_ID: solana_pubkey::Pubkey =
        solana_pubkey::pubkey!("4FB6wE3PLQS77we7Xw6gynJyMdMn1W3k1pNyHGXtF6JK");
    pub mod instructions {
        pub mod deposit {
            pub const DISCRIMINATOR: [u8; 8] = [242, 35, 198, 137, 82, 225, 242, 182];
        }
        pub mod finalize_closure {
            pub const DISCRIMINATOR: [u8; 8] = [181, 29, 170, 134, 97, 69, 219, 164];
        }
        pub mod initiate_closure {
            pub const DISCRIMINATOR: [u8; 8] = [4, 142, 22, 62, 22, 130, 220, 25];
        }
        pub mod settle_payment {
            pub const DISCRIMINATOR: [u8; 8] = [129, 7, 163, 250, 122, 226, 158, 249];
        }
    }
    pub mod accounts {
        pub mod UserVault {
            pub const DISCRIMINATOR: [u8; 8] = [23, 76, 96, 159, 210, 10, 5, 22];
        }
    }
}
pub mod tip_distribution {
    pub const PROGRAM_ID: solana_pubkey::Pubkey =
        solana_pubkey::pubkey!("49dhf8Gf1KDqDQ8UeWe6mc9ZJ9wjzwisTkGZjZNQCgKz");
    pub mod instructions {
        pub mod claim {
            pub const DISCRIMINATOR: [u8; 8] = [62, 198, 214, 193, 213, 159, 108, 210];
        }
        pub mod close_claim_status {
            pub const DISCRIMINATOR: [u8; 8] = [163, 214, 191, 165, 245, 188, 17, 185];
        }
        pub mod close_tip_distribution_account {
            pub const DISCRIMINATOR: [u8; 8] = [47, 136, 208, 190, 125, 243, 74, 227];
        }
        pub mod initialize {
            pub const DISCRIMINATOR: [u8; 8] = [175, 175, 109, 31, 13, 152, 155, 237];
        }
        pub mod initialize_tip_distribution_account {
            pub const DISCRIMINATOR: [u8; 8] = [120, 191, 25, 182, 111, 49, 179, 55];
        }
        pub mod update_config {
            pub const DISCRIMINATOR: [u8; 8] = [29, 158, 252, 191, 10, 83, 219, 99];
        }
        pub mod upload_merkle_root {
            pub const DISCRIMINATOR: [u8; 8] = [70, 3, 110, 29, 199, 190, 205, 176];
        }
    }
    pub mod accounts {
        pub mod ClaimStatus {
            pub const DISCRIMINATOR: [u8; 8] = [22, 183, 249, 157, 247, 95, 150, 96];
        }
        pub mod Config {
            pub const DISCRIMINATOR: [u8; 8] = [155, 12, 170, 224, 30, 250, 204, 130];
        }
        pub mod TipDistributionAccount {
            pub const DISCRIMINATOR: [u8; 8] = [85, 64, 113, 198, 234, 94, 120, 123];
        }
    }
}
pub mod tip_payment {
    pub const PROGRAM_ID: solana_pubkey::Pubkey =
        solana_pubkey::pubkey!("3FUZ2qcHUebKbRCJCaYEHffYBbXjL8tJxHx36GcihXcw");
    pub mod instructions {
        pub mod change_block_builder {
            pub const DISCRIMINATOR: [u8; 8] = [134, 80, 38, 137, 165, 21, 114, 123];
        }
        pub mod change_tip_receiver {
            pub const DISCRIMINATOR: [u8; 8] = [69, 99, 22, 71, 11, 231, 86, 143];
        }
        pub mod initialize {
            pub const DISCRIMINATOR: [u8; 8] = [175, 175, 109, 31, 13, 152, 155, 237];
        }
    }
    pub mod accounts {
        pub mod Config {
            pub const DISCRIMINATOR: [u8; 8] = [155, 12, 170, 224, 30, 250, 204, 130];
        }
        pub mod TipPaymentAccount {
            pub const DISCRIMINATOR: [u8; 8] = [201, 33, 244, 116, 224, 68, 97, 40];
        }
    }
}
