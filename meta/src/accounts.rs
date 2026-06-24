pub const TIP_ACCOUNTS: [(solana_pubkey::Pubkey, u8); 8] = [
    (solana_pubkey::pubkey!("Ft2rsPoySMH2UTARxEur8kSAS2no59WdNyMhQj8Ys1nh"), 255),
    (solana_pubkey::pubkey!("Ch1f5y6mJVcJFtwooaxw3dLvN86KTpijpoCrJjLytEx5"), 255),
    (solana_pubkey::pubkey!("FB97VBYQJZGosNLvFPDP9HB4db8H998B51uwAZs4a7Ph"), 253),
    (solana_pubkey::pubkey!("4LR2C9j1UHXiGkda4EVT1BXC6RJuHAiYY3rYCYihbrAz"), 255),
    (solana_pubkey::pubkey!("DZ1YvuyCrZXMD6tTzBXr2r5f5wimmFHgAREZMsQqnMpk"), 254),
    (solana_pubkey::pubkey!("9oJoM4vkx9a4HNfKNkZ94wk2PoYNk1YvEo2qRvH1RiXr"), 254),
    (solana_pubkey::pubkey!("32PQgBd9AjD81PnAawffTdcd4U4bL17DWbivqnpRNctL"), 253),
    (solana_pubkey::pubkey!("C34LvUyitLFRAQVh8z2P5eKE3JjscqzfdGJjWLPDcLC1"), 254),
];
pub const TIP_PAYMENT_CONFIG_ACCOUNT: (solana_pubkey::Pubkey, u8) =
    (solana_pubkey::pubkey!("E2GdYQfPKg8RouQgnxbRx6F3WHwMJCrZcn8ULUBSH51N"), 255);
pub const TIP_DISTRIBUTION_CONFIG_ACCOUNT: (solana_pubkey::Pubkey, u8) =
    (solana_pubkey::pubkey!("9fUsLNoGCP3NjEHaE1fimVEtDYGR6BaWC33D2hZRPFu9"), 254);
pub const TIP_DISTRIBUTION_ACCOUNT: (solana_pubkey::Pubkey, u8) =
    (solana_pubkey::pubkey!("4aWC2dFqHC2RVfSXcKF3ChqNy9QAJQkSccpzEt72Lunv"), 255);
pub const TIP_DISTRIBUTION_CLAIM_STATUS_ACCOUNT: (solana_pubkey::Pubkey, u8) =
    (solana_pubkey::pubkey!("568u1HXq26y64Uu22UWaMKyc43rDa7Hum8QkKsY9yVgB"), 255);

/// Marketplace settlement authority permitted to call `settle_payment_authorized`
/// on behalf of bidders, so many settles can be batched into one authority-signed
/// transaction (bidder is not a tx signer, pays no fee).
///
/// TODO(authority-source): PLACEHOLDER value. Before any real deployment either
///   (a) replace this with the production authority pubkey, or
///   (b) swap the on-chain check to read the authority from a config PDA.
/// The matching keypair for this placeholder lives only in the escrow test
/// fixtures, so a deploy that forgets to change it is exploitable.
pub const SETTLEMENT_AUTHORITY: solana_pubkey::Pubkey =
    solana_pubkey::pubkey!("FtrsBcaUqBwjvjb4A5Z2r67HkkoK84mBBA1wWDyLESAN");
