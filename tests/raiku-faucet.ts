import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { RaikuFaucet } from "../target/types/raiku_faucet";
import {
  createMint,
  mintTo,
  getAccount,
  getOrCreateAssociatedTokenAccount,
} from "@solana/spl-token";
import { assert } from "chai";

describe("raiku faucet", () => {
  anchor.setProvider(anchor.AnchorProvider.env());

  const program = anchor.workspace.raikuFaucet as Program<RaikuFaucet>;
  const provider = anchor.AnchorProvider.env();

  let raikuMint: anchor.web3.PublicKey;
  let faucetPda: anchor.web3.PublicKey;
  let faucetTokenAccount: anchor.web3.PublicKey;

  function loadRaikuMintKeypair(): anchor.web3.Keypair {
    const keypairJson = process.env.RAIKU_MINT_KEYPAIR;
    if (!keypairJson) {
      throw new Error("RAIKU_MINT_KEYPAIR environment variable not set");
    }
    return anchor.web3.Keypair.fromSecretKey(
      new Uint8Array(JSON.parse(keypairJson))
    );
  }

  before(async () => {
    const mintKeypair = loadRaikuMintKeypair();
    raikuMint = mintKeypair.publicKey;

    // Check if mint already exists (created by escrow-contract tests)
    const mintInfo = await provider.connection.getAccountInfo(raikuMint);
    if (!mintInfo) {
      console.log("Creating RAIKU mint for faucet tests...");
      await createMint(
        provider.connection,
        provider.wallet.payer,
        provider.wallet.publicKey,
        null,
        9,
        mintKeypair
      );
    } else {
      console.log("RAIKU mint already exists, reusing...");
    }
    console.log("RAIKU Mint:", raikuMint.toString());

    // Derive faucet PDA
    [faucetPda] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("faucet")],
      program.programId
    );
    console.log("Faucet PDA:", faucetPda.toString());

    // Derive faucet token account
    faucetTokenAccount = anchor.utils.token.associatedAddress({
      mint: raikuMint,
      owner: faucetPda,
    });
    console.log("Faucet Token Account:", faucetTokenAccount.toString());
  });

  it("Initializes the faucet", async () => {
    await program.methods.initialize().rpc();

    // Verify faucet account exists
    const faucetAccount = await program.account.faucet.fetch(faucetPda);
    assert.ok(faucetAccount, "Faucet account should exist");

    // Verify faucet token account exists
    const tokenAccountInfo = await getAccount(
      provider.connection,
      faucetTokenAccount
    );
    assert.equal(
      tokenAccountInfo.mint.toString(),
      raikuMint.toString(),
      "Token account mint should match RAIKU mint"
    );
    assert.equal(
      tokenAccountInfo.owner.toString(),
      faucetPda.toString(),
      "Token account owner should be faucet PDA"
    );
  });

  it("Tops up faucet with RAIKU tokens", async () => {
    const topUpAmount = 10000 * 10 ** 9; // 10,000 RAIKU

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
    assert.equal(
      tokenAccountInfo.amount.toString(),
      topUpAmount.toString(),
      "Faucet should have topped up balance"
    );
  });

  it("Swaps SOL for RAIKU tokens", async () => {
    const user = anchor.web3.Keypair.generate();

    // Airdrop SOL to user
    const airdropSig = await provider.connection.requestAirdrop(
      user.publicKey,
      5 * anchor.web3.LAMPORTS_PER_SOL
    );
    await provider.connection.confirmTransaction(airdropSig);

    const swapAmount = new anchor.BN(1 * 10 ** 9); // 1 SOL = 1 RAIKU

    const userSolBefore = await provider.connection.getBalance(user.publicKey);
    const faucetSolBefore = await provider.connection.getBalance(faucetPda);
    const faucetTokenBefore = await getAccount(
      provider.connection,
      faucetTokenAccount
    );

    // Get user token account address
    const userTokenAccount = anchor.utils.token.associatedAddress({
      mint: raikuMint,
      owner: user.publicKey,
    });

    await program.methods
      .swap(swapAmount)
      .accounts({
        user: user.publicKey,
      })
      .signers([user])
      .rpc();

    const userSolAfter = await provider.connection.getBalance(user.publicKey);
    const faucetSolAfter = await provider.connection.getBalance(faucetPda);
    const faucetTokenAfter = await getAccount(
      provider.connection,
      faucetTokenAccount
    );
    const userTokenAccountInfo = await getAccount(
      provider.connection,
      userTokenAccount
    );

    // User SOL decreased (swap amount + fees)
    assert.ok(
      userSolAfter < userSolBefore - swapAmount.toNumber(),
      "User SOL should decrease by at least swap amount"
    );

    // Faucet SOL increased
    assert.equal(
      faucetSolAfter,
      faucetSolBefore + swapAmount.toNumber(),
      "Faucet SOL should increase by swap amount"
    );

    // Faucet RAIKU decreased
    assert.equal(
      faucetTokenAfter.amount.toString(),
      (
        BigInt(faucetTokenBefore.amount.toString()) -
        BigInt(swapAmount.toString())
      ).toString(),
      "Faucet RAIKU should decrease by swap amount"
    );

    // User RAIKU increased
    assert.equal(
      userTokenAccountInfo.amount.toString(),
      swapAmount.toString(),
      "User should receive RAIKU tokens"
    );
  });

  it("Fails with zero amount", async () => {
    const user = anchor.web3.Keypair.generate();

    const airdropSig = await provider.connection.requestAirdrop(
      user.publicKey,
      anchor.web3.LAMPORTS_PER_SOL
    );
    await provider.connection.confirmTransaction(airdropSig);

    try {
      await program.methods
        .swap(new anchor.BN(0))
        .accounts({
          user: user.publicKey,
        })
        .signers([user])
        .rpc();
      assert.fail("Should have failed with InvalidAmount");
    } catch (err) {
      assert.include(err.message, "InvalidAmount");
    }
  });

  it("Fails with insufficient faucet balance", async () => {
    const user = anchor.web3.Keypair.generate();

    const airdropSig = await provider.connection.requestAirdrop(
      user.publicKey,
      100 * anchor.web3.LAMPORTS_PER_SOL
    );
    await provider.connection.confirmTransaction(airdropSig);

    // Try to swap more than faucet has
    const faucetTokenInfo = await getAccount(
      provider.connection,
      faucetTokenAccount
    );
    const excessiveAmount = new anchor.BN(
      (BigInt(faucetTokenInfo.amount.toString()) + BigInt(1000 * 10 ** 9)).toString()
    );

    try {
      await program.methods
        .swap(excessiveAmount)
        .accounts({
          user: user.publicKey,
        })
        .signers([user])
        .rpc();
      assert.fail("Should have failed with InsufficientFaucetBalance");
    } catch (err) {
      assert.include(err.message, "InsufficientFaucetBalance");
    }
  });
});
