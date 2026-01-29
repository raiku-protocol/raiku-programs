import "dotenv/config";
import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { EscrowContract } from "../target/types/escrow_contract";
import { assert } from "chai";

// Must match WITHDRAWAL_COOLDOWN_PERIOD in the Rust contract
// AUCTION_DURATION (100) + LOOKAHEAD_SLOTS (150) + CLOSURE_DETECTION_BUFFER (50)
const CLOSING_PERIOD = 300;

describe("escrow contract", () => {
  anchor.setProvider(anchor.AnchorProvider.env());

  const program = anchor.workspace.escrowContract as Program<EscrowContract>;
  const provider = anchor.AnchorProvider.env();

  let user: anchor.web3.PublicKey;
  let userVault: anchor.web3.PublicKey;

  before(async () => {
    user = provider.wallet.publicKey;
    [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("user-vault"), user.toBuffer()],
      program.programId
    );
  });

  async function waitForSlot(targetSlot: number): Promise<void> {
    let currentSlot = await provider.connection.getSlot();
    while (currentSlot < targetSlot) {
      await new Promise((resolve) => setTimeout(resolve, 400));
      currentSlot = await provider.connection.getSlot();
    }
  }

  function loadMarketplaceServiceKeypair(): anchor.web3.Keypair {
    const keypairJson = process.env.RAIKU_MARKETPLACE_SERVICE_KEYPAIR;
    if (!keypairJson) {
      throw new Error(
        "RAIKU_MARKETPLACE_SERVICE_KEYPAIR environment variable not set"
      );
    }
    return anchor.web3.Keypair.fromSecretKey(
      new Uint8Array(JSON.parse(keypairJson))
    );
  }

  function loadTreasuryKeypairs(): anchor.web3.Keypair[] {
    const treasuryKeypairsJson = process.env.RAIKU_TREASURY_KEYPAIRS;
    if (!treasuryKeypairsJson) {
      throw new Error("RAIKU_TREASURY_KEYPAIRS environment variable not set");
    }
    const keypairs = JSON.parse(treasuryKeypairsJson);
    if (!Array.isArray(keypairs) || keypairs.length !== 1) {
      throw new Error(
        "RAIKU_TREASURY_KEYPAIRS must be an array of 1 keypair array"
      );
    }
    return keypairs.map((kp: number[]) =>
      anchor.web3.Keypair.fromSecretKey(new Uint8Array(kp))
    );
  }

  describe("deposit", () => {
    it("Deposits SOL into escrow successfully", async () => {
      const depositAmount = 500 * anchor.web3.LAMPORTS_PER_SOL; // 500 tokens

      let userInitialSol = await provider.connection.getBalance(user);
      assert.isAbove(userInitialSol, depositAmount);

      // Make the deposit
      await program.methods.deposit(new anchor.BN(depositAmount)).rpc();

      const vaultAccount = await program.account.userVault.fetch(userVault);
      assert.equal(
        vaultAccount.owner.toString(),
        user.toString(),
        "Vault owner should match user"
      );

      // Fetch final balances and calculate rent exemption
      const userFinalSol = await provider.connection.getBalance(user);
      const vaultFinalSol = await provider.connection.getBalance(
        userVault
      );
      const vaultAccountInfo = await provider.connection.getAccountInfo(
        userVault
      );
      const vaultRentExemption =
        await provider.connection.getMinimumBalanceForRentExemption(
          vaultAccountInfo.space
        );
      const fee = 5000; // determined from running it once

      // Check that the user's balance has decreased and the vault's balance has increased.
      assert.equal(
        userFinalSol,
        userInitialSol - depositAmount - vaultRentExemption - fee,
        "User token balance should be reduced"
      );

      assert.equal(
        vaultFinalSol,
        depositAmount + vaultRentExemption,
        "Vault token balance should match deposit amount"
      );
    });
  });

  describe("settle_payment", () => {
    let treasuryAccounts: anchor.web3.PublicKey[];
    let marketplaceServiceKeypair: anchor.web3.Keypair;

    before(async () => {
      marketplaceServiceKeypair = loadMarketplaceServiceKeypair();
      treasuryAccounts = loadTreasuryKeypairs().map((kp) => kp.publicKey);

      // Airdrop SOL to marketplace service for transaction fees
      const airdropSig = await provider.connection.requestAirdrop(
        marketplaceServiceKeypair.publicKey,
        2 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropSig);

      // Initialize vault with a deposit from the user
      const depositAmount = new anchor.BN(5000 * 10 ** 9);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully settles payment to treasury", async () => {
      const settleAmount = 1_000 * anchor.web3.LAMPORTS_PER_SOL;

      // Record the initial balances
      const vaultInitialSol = await provider.connection.getBalance(userVault);
      const treasuryInitialSol = await provider.connection.getBalance(
        treasuryAccounts[0]
      );

      // Execute the settle_payment instruction
      await program.methods
        .settlePayment(user, new anchor.BN(settleAmount))
        .accounts({
          marketplaceAuthority: marketplaceServiceKeypair.publicKey,
          treasuryAccount: treasuryAccounts[0],
        })
        .signers([marketplaceServiceKeypair])
        .rpc();

      // Record the final balances
      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const treasuryFinalSol = await provider.connection.getBalance(
        treasuryAccounts[0]
      );

      // Assertions
      assert.equal(
        vaultFinalSol,
        vaultInitialSol - settleAmount,
        "Vault deposited_amount should be reduced"
      );

      assert.equal(
        treasuryFinalSol,
        treasuryInitialSol + settleAmount,
        "Treasury token balance should increase"
      );
    });

    it("Fails when called by unauthorized account", async () => {
      const unauthorizedKeypair = anchor.web3.Keypair.generate();

      const airdropSig = await provider.connection.requestAirdrop(
        unauthorizedKeypair.publicKey,
        anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropSig);

      const settleAmount = 100 * anchor.web3.LAMPORTS_PER_SOL;

      try {
        await program.methods
          .settlePayment(user, new anchor.BN(settleAmount))
          .accounts({
            marketplaceAuthority: unauthorizedKeypair.publicKey,
            treasuryAccount: treasuryAccounts[0],
          })
          .signers([unauthorizedKeypair])
          .rpc();
        assert.fail("Should have failed with unauthorized error");
      } catch (err) {
        assert.include(
          err.message,
          "UnauthorizedMarketplace",
          "Should fail with UnauthorizedMarketplace error"
        );
      }
    });

    it("Fails with insufficient balance", async () => {
      const vaultBalance = await provider.connection.getBalance(userVault);
      const excessiveAmount =
        vaultBalance + 1000 * anchor.web3.LAMPORTS_PER_SOL;

      try {
        await program.methods
          .settlePayment(user, new anchor.BN(excessiveAmount))
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            treasuryAccount: treasuryAccounts[0],
          })
          .signers([marketplaceServiceKeypair])
          .rpc();
        assert.fail("Should have failed with insufficient balance error");
      } catch (err) {
        assert.include(
          err.message,
          "InsufficientBalance",
          "Should fail with InsufficientBalance error"
        );
      }
    });

    it("Fails with zero amount", async () => {
      const zeroAmount = new anchor.BN(0);

      try {
        await program.methods
          .settlePayment(user, zeroAmount)
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            treasuryAccount: treasuryAccounts[0],
          })
          .signers([marketplaceServiceKeypair])
          .rpc();
        assert.fail("Should have failed with ZeroSettlement error");
      } catch (err) {
        assert.include(
          err.message,
          "ZeroSettlement",
          "Should fail with ZeroSettlement error"
        );
      }
    });
  });

  describe("initiate_closure", () => {

    beforeEach(async () => {
      // Deposit to ensure vault exists and any pending closure is cancelled
      const depositAmount = new anchor.BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully initiates account closure", async () => {

      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Execute the initiate_closure instruction, and record the slot
      const txSig = await program.methods
        .initiateClosure()
        .rpc();
      let confirmation = await provider.connection.confirmTransaction(txSig);
      const slotProcessed = confirmation.context.slot;

      // Record the final vault balance and slot
      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const vaultData = await program.account.userVault.fetch(userVault);

      // Assert: balance has not changed
      assert.equal(
        vaultFinalSol,
        vaultInitialSol,
        "Vault amount should not change"
      );

      // Assert: proper closing slot was stored
      assert.equal(
        vaultData.closingAt.toNumber(),
        slotProcessed + CLOSING_PERIOD,
        "Closing slot should be current slot plus cooldown period"
      );
    });

    it("Fails when account is already marked for closure", async () => {
      // Initiate closure once
      const txSig = await program.methods
        .initiateClosure()
        .rpc();
      await provider.connection.confirmTransaction(txSig);

      // Second initiation should fail
      try {
        await program.methods
          .initiateClosure()
          .rpc();
        assert.fail("Should have failed with AlreadyClosing");
      } catch (err) {
        assert.include(
          err.message,
          "AlreadyClosing",
          "Should fail with AlreadyClosing error"
        );
      }
    });
  });

  describe.skip("finalize_closure", () => {
    beforeEach(async () => {
      // Deposit to ensure vault exists and any pending closure is cancelled
      const depositAmount = new anchor.BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully closes account and returns funds", async () => {
      const userInitialSol = await provider.connection.getBalance(user);
      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Initiate closure
      const txSig = await program.methods.initiateClosure().rpc();
      const confirmation = await provider.connection.confirmTransaction(txSig);
      const closingSlot = confirmation.context.slot + CLOSING_PERIOD;

      // Wait for the cooldown period to pass
      await waitForSlot(closingSlot);

      // Finalize the closure
      await program.methods.finalizeClosure().rpc();

      // Verify vault account is closed (no longer exists)
      const vaultAccountInfo = await provider.connection.getAccountInfo(userVault);
      assert.isNull(vaultAccountInfo, "Vault account should be closed");

      // Verify user got their funds back (minus transaction fees)
      const userFinalSol = await provider.connection.getBalance(user);
      assert.isAbove(
        userFinalSol,
        userInitialSol - 20000, // Allow for transaction fees
        "User should have received funds back"
      );
    });

    it("Fails when closure not initiated", async () => {
      try {
        await program.methods.finalizeClosure().rpc();
        assert.fail("Should have failed with ClosingNotInitiated");
      } catch (err) {
        assert.include(
          err.message,
          "ClosingNotInitiated",
          "Should fail with ClosingNotInitiated error"
        );
      }
    });

    it("Fails when cooldown period has not elapsed", async () => {
      // Initiate closure
      await program.methods.initiateClosure().rpc();

      // Try to finalize immediately (before cooldown)
      try {
        await program.methods.finalizeClosure().rpc();
        assert.fail("Should have failed with UnripeForClosing");
      } catch (err) {
        assert.include(
          err.message,
          "UnripeForClosing",
          "Should fail with UnripeForClosing error"
        );
      }
    });
  });

  describe("deposit cancels closure", () => {
    before(async () => {
      // Ensure vault exists
      const depositAmount = new anchor.BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Deposit cancels pending closure", async () => {
      // Initiate closure
      await program.methods.initiateClosure().rpc();

      // Verify closure is pending
      let vaultData = await program.account.userVault.fetch(userVault);
      assert.isNotNull(vaultData.closingAt, "Closure should be pending");

      // Make a deposit
      const depositAmount = new anchor.BN(50 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();

      // Verify closure is cancelled
      vaultData = await program.account.userVault.fetch(userVault);
      assert.isNull(vaultData.closingAt, "Closure should be cancelled after deposit");
    });
  });
});
