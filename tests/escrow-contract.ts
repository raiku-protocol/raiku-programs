import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { EscrowContract } from "../target/types/escrow_contract";
import {
  createMint,
  createAccount,
  mintTo,
  getAccount,
} from "@solana/spl-token";
import { assert } from "chai";

describe("escrow contract", () => {
  // Configure the client to use the local cluster.
  anchor.setProvider(anchor.AnchorProvider.env());

  const program = anchor.workspace.escrowContract as Program<EscrowContract>;
  const provider = anchor.AnchorProvider.env();

  it("Deposits RAIKU tokens successfully", async () => {
    const mintKeypairJson = process.env.RAIKU_MINT_KEYPAIR;
    if (!mintKeypairJson) {
      throw new Error("RAIKU_MINT_KEYPAIR environment variable not set");
    }
    const mintKeypair = anchor.web3.Keypair.fromSecretKey(
      new Uint8Array(JSON.parse(mintKeypairJson))
    );

    // Create RAIKU mint with the hardcoded address
    const raikuMint = await createMint(
      provider.connection,
      provider.wallet.payer,
      provider.wallet.publicKey,
      null,
      9, // 9 decimals
      mintKeypair
    );
    console.log("RAIKU Mint:", raikuMint.toString());

    // Create user token account
    const user = provider.wallet.publicKey;
    const userTokenAccount = await createAccount(
      provider.connection,
      provider.wallet.payer,
      raikuMint,
      user
    );

    // Mint 1000 RAIKU tokens to user
    const mintAmount = 1000 * 10 ** 9; // 1000 tokens with 9 decimals
    await mintTo(
      provider.connection,
      provider.wallet.payer,
      raikuMint,
      userTokenAccount,
      provider.wallet.publicKey,
      mintAmount
    );

    // Execute deposit - Anchor derives all accounts automatically
    const depositAmount = new anchor.BN(500 * 10 ** 9); // 500 tokens
    await program.methods.deposit(depositAmount).rpc();

    // Derive PDAs for verification
    const [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("user-vault"), user.toBuffer()],
      program.programId
    );

    const vaultTokenAccount = anchor.utils.token.associatedAddress({
      mint: raikuMint,
      owner: userVault,
    });

    // Verify user vault state
    const vaultAccount = await program.account.userVault.fetch(userVault);
    assert.equal(
      vaultAccount.owner.toString(),
      user.toString(),
      "Vault owner should match user"
    );
    assert.equal(
      vaultAccount.depositedAmount.toString(),
      depositAmount.toString(),
      "Deposited amount should match"
    );

    // Verify tokens were transferred
    const userTokenAccountInfo = await getAccount(
      provider.connection,
      userTokenAccount
    );
    const vaultTokenAccountInfo = await getAccount(
      provider.connection,
      vaultTokenAccount
    );

    assert.equal(
      userTokenAccountInfo.amount.toString(),
      (mintAmount - depositAmount.toNumber()).toString(),
      "User token balance should be reduced"
    );
    assert.equal(
      vaultTokenAccountInfo.amount.toString(),
      depositAmount.toString(),
      "Vault token balance should match deposit amount"
    );
  });
});
