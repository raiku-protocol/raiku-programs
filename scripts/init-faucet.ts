import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { RaikuFaucet } from "../target/types/raiku_faucet";
import {
  createMint,
  mintTo,
  getAccount,
  getOrCreateAssociatedTokenAccount,
} from "@solana/spl-token";

// Hardcoded in escrow-contract - update if changed
const TREASURY_ACCOUNT_IN_PROGRAM = "2B2fgqbosRmRh5Jfee1CcguK748eHpMAATiJvBvT2xDa";

async function main() {
  anchor.setProvider(anchor.AnchorProvider.env());
  const program = anchor.workspace.raikuFaucet as Program<RaikuFaucet>;
  const provider = anchor.AnchorProvider.env();

  // Load mint keypair from env
  const keypairJson = process.env.RAIKU_MINT_KEYPAIR;
  if (!keypairJson) {
    throw new Error("RAIKU_MINT_KEYPAIR environment variable not set");
  }
  const mintKeypair = anchor.web3.Keypair.fromSecretKey(
    new Uint8Array(JSON.parse(keypairJson))
  );
  const raikuMint = mintKeypair.publicKey;

  // Create mint if it doesn't exist
  const mintInfo = await provider.connection.getAccountInfo(raikuMint);
  if (!mintInfo) {
    console.log("Creating RAIKU mint...");
    await createMint(
      provider.connection,
      provider.wallet.payer,
      provider.wallet.publicKey,
      null,
      9,
      mintKeypair
    );
  }
  console.log("RAIKU Mint:", raikuMint.toString());

  // Derive faucet PDA
  const [faucetPda] = anchor.web3.PublicKey.findProgramAddressSync(
    [Buffer.from("faucet")],
    program.programId
  );
  console.log("Faucet PDA:", faucetPda.toString());

  // Derive faucet token account
  const faucetTokenAccount = anchor.utils.token.associatedAddress({
    mint: raikuMint,
    owner: faucetPda,
  });
  console.log("Faucet Token Account:", faucetTokenAccount.toString());

  // Initialize faucet
  console.log("\nInitializing faucet...");
  try {
    await program.methods.initialize().rpc();
    console.log("Faucet initialized!");
  } catch (e: any) {
    if (e.message?.includes("already in use")) {
      console.log("Faucet already initialized, skipping...");
    } else {
      throw e;
    }
  }

  // Mint tokens to faucet
  const topUpAmount = 10_000 * 10 ** 9; // 10,000 RAIKU
  console.log(`\nMinting ${topUpAmount / 10 ** 9} RAIKU to faucet...`);
  await mintTo(
    provider.connection,
    provider.wallet.payer,
    raikuMint,
    faucetTokenAccount,
    provider.wallet.publicKey,
    topUpAmount
  );

  const tokenAccountInfo = await getAccount(
    provider.connection,
    faucetTokenAccount
  );
  console.log(
    `Faucet balance: ${Number(tokenAccountInfo.amount) / 10 ** 9} RAIKU`
  );

  // === Treasury Setup ===
  console.log("\n=== Treasury Setup ===");

  const treasuryKeypairsJson = process.env.RAIKU_TREASURY_KEYPAIRS;
  if (!treasuryKeypairsJson) {
    throw new Error("RAIKU_TREASURY_KEYPAIRS environment variable not set");
  }

  const keypairs = JSON.parse(treasuryKeypairsJson);
  const treasuryKeypair = anchor.web3.Keypair.fromSecretKey(
    new Uint8Array(keypairs[0])
  );
  console.log("Treasury wallet:", treasuryKeypair.publicKey.toString());

  // Derive and create the ATA for this treasury wallet
  const treasuryAta = anchor.utils.token.associatedAddress({
    mint: raikuMint,
    owner: treasuryKeypair.publicKey,
  });
  console.log("Treasury token account (ATA):", treasuryAta.toString());

  if (treasuryAta.toString() !== TREASURY_ACCOUNT_IN_PROGRAM) {
    throw new Error(
      `Treasury ATA mismatch! Program expects ${TREASURY_ACCOUNT_IN_PROGRAM}, got ${treasuryAta.toString()}`
    );
  }

  console.log("Creating treasury token account...");
  await getOrCreateAssociatedTokenAccount(
    provider.connection,
    provider.wallet.payer,
    raikuMint,
    treasuryKeypair.publicKey
  );
  console.log("Treasury token account created!");

  console.log("\nDone!");
}

main().catch(console.error);
