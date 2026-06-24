#![allow(non_snake_case)]
pub mod escrow_contract {
    pub const PROGRAM_ID: solana_pubkey::Pubkey =
        solana_pubkey::pubkey!("ZXg7U1Jp2SQ4NEdzAW3F678CNjbkeS71GyVj6TesmJY");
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
        pub mod settle_payment_authorized {
            pub const DISCRIMINATOR: [u8; 8] = [229, 183, 155, 6, 232, 152, 74, 1];
        }
    }
    pub mod accounts {
        pub mod UserVault {
            pub const DISCRIMINATOR: [u8; 8] = [23, 76, 96, 159, 210, 10, 5, 22];
        }
    }
    pub mod errors {
        #[repr(u32)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ErrorCode {
            /// Deposit amount must be greater than the minimum
            DepositBelowMinimum = 6000,
            /// Arithmetic overflow
            Overflow = 6001,
            /// Invalid tip account: destination must be a valid tip-payment PDA
            InvalidTipAccount = 6002,
            /// Insufficient balance in vault
            InsufficientBalance = 6003,
            /// Vault owner does not match expected user
            InvalidVaultOwner = 6004,
            /// Settling payments of zero value is not allowed
            ZeroSettlement = 6005,
            /// Cannot initiate closure because account is already closing
            AlreadyClosing = 6006,
            /// You must initiate closure before you can finalize it
            ClosingNotInitiated = 6007,
            /// Closing is initiated, but the waiting period has not yet elapsed
            UnripeForClosing = 6008,
            /// Signer is not the configured marketplace settlement authority
            InvalidSettlementAuthority = 6009,
        }
    }
}
pub mod tip_distribution {
    pub const PROGRAM_ID: solana_pubkey::Pubkey =
        solana_pubkey::pubkey!("ACtcK99427U2aqQN8LqJx286fHoTX3kTM6VxFogw2qew");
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
    pub mod errors {
        #[repr(u32)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ErrorCode {
            /// Account failed validation.
            AccountValidationFailure = 6000,
            /// Encountered an arithmetic under/overflow error.
            ArithmeticError = 6001,
            /// Supplied epoch does not match current epoch.
            InvalidEpoch = 6002,
            /// Validator's commission basis points must be less than or equal to the Config account's max_validator_commission_bps.
            MaxValidatorCommissionFeeBpsExceeded = 6003,
            /// The given TipDistributionAccount is not ready to be closed.
            PrematureCloseTipDistributionAccount = 6004,
            /// Unauthorized signer.
            Unauthorized = 6005,
            /// The tip distribution account has expired.
            ExpiredTipDistributionAccount = 6006,
            /// The maximum number of funds to be claimed has been exceeded.
            ExceedsMaxClaim = 6007,
            /// The maximum number of claims has been exceeded.
            ExceedsMaxNumNodes = 6008,
            /// A merkle root has already been uploaded for this account.
            MerkleRootAlreadyUploaded = 6009,
            /// No merkle root has been uploaded for this account.
            MerkleRootNotUploaded = 6010,
            /// Invalid merkle proof.
            InvalidProof = 6011,
            /// The claim status account is not ready to be closed.
            PrematureCloseClaimStatus = 6012,
            /// The claim would leave the tip distribution account below its rent-exempt minimum.
            InsufficientFunds = 6013,
        }
    }
}
pub mod tip_payment {
    pub const PROGRAM_ID: solana_pubkey::Pubkey =
        solana_pubkey::pubkey!("2gwwdVTvEgXBnLKU8Dytb1aHiZ5AdJASUoeD2LLThBbX");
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
    pub mod errors {
        #[repr(u32)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ErrorCode {
            ArithmeticError = 6000,
            InvalidFee = 6001,
            InvalidTipReceiver = 6002,
            InvalidBlockBuilder = 6003,
        }
    }
}
