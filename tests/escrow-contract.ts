import "dotenv/config";
import * as anchor from "@anchor-lang/core";
import { Program } from "@anchor-lang/core";
import type { EscrowContract } from "../target/types/escrow_contract";
import { assert } from "chai";
import { BN } from "bn.js";

// Must match CLOSURE_SETTLEMENT_SLOTS in the Rust contract
const CLOSURE_SETTLEMENT_SLOTS = 16;

// Tip Payment Program ID - must match the constant in lib.rs
const TIP_PAYMENT_PROGRAM_ID = new anchor.web3.PublicKey(
  "2gwwdVTvEgXBnLKU8Dytb1aHiZ5AdJASUoeD2LLThBbX"
);

// Derive all 8 tip payment PDAs
function deriveTipPaymentPDAs(): anchor.web3.PublicKey[] {
  const seeds = [
    "TIP_ACCOUNT_0",
    "TIP_ACCOUNT_1",
    "TIP_ACCOUNT_2",
    "TIP_ACCOUNT_3",
    "TIP_ACCOUNT_4",
    "TIP_ACCOUNT_5",
    "TIP_ACCOUNT_6",
    "TIP_ACCOUNT_7",
  ];
  return seeds.map((seed) => {
    const [pda] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from(seed)],
      TIP_PAYMENT_PROGRAM_ID
    );
    return pda;
  });
}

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

  async function getEpochForTransaction(txSig: string): Promise<number> {
    let tx = null;
    for (let i = 0; i < 10; i++) {
      tx = await provider.connection.getTransaction(txSig, {
        commitment: "confirmed",
        maxSupportedTransactionVersion: 0,
      });
      if (tx) break;
      await new Promise((resolve) => setTimeout(resolve, 400));
    }
    if (!tx) throw new Error("Transaction not found after retries");
    const epochSchedule = await provider.connection.getEpochSchedule();
    return epochSchedule.getEpoch(tx.slot);
  }

  async function waitForNextEpoch(): Promise<void> {
    const { epoch } = await provider.connection.getEpochInfo();
    let current = epoch;
    while (current <= epoch) {
      await new Promise((resolve) => setTimeout(resolve, 400));
      ({ epoch: current } = await provider.connection.getEpochInfo());
    }
  }

  describe("deposit", () => {
    it("Deposits SOL into escrow successfully", async () => {
      const depositAmount = 500 * anchor.web3.LAMPORTS_PER_SOL; // 500 tokens

      let userInitialSol = await provider.connection.getBalance(user);
      assert.isAbove(userInitialSol, depositAmount);

      // Make the deposit
      await program.methods.deposit(new BN(depositAmount)).rpc();

      const vaultAccount = await program.account.userVault.fetch(userVault);
      assert.equal(
        vaultAccount.owner.toString(),
        user.toString(),
        "Vault owner should match user"
      );

      // Fetch final balances and calculate rent exemption
      const userFinalSol = await provider.connection.getBalance(user);
      const vaultFinalSol = await provider.connection.getBalance(userVault);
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
    let tipAccounts: anchor.web3.PublicKey[];

    before(async () => {
      tipAccounts = deriveTipPaymentPDAs();

      // Initialize vault with a deposit from the user
      const depositAmount = new BN(5000 * 10 ** 9);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully settles payment to tip account", async () => {
      const settleAmount = 1_000 * anchor.web3.LAMPORTS_PER_SOL;
      const tipAccount = tipAccounts[0];

      // Record the initial balances
      const vaultInitialSol = await provider.connection.getBalance(userVault);
      const tipInitialSol = await provider.connection.getBalance(tipAccount);

      // Execute the settle_payment instruction (slot=1, nonce=1 for uniqueness)
      await program.methods
        .settlePayment(
          new BN(1),
          new BN(1),
          new BN(settleAmount)
        )
        .accounts({
          tipAccount: tipAccount,
        })
        .rpc();

      // Record the final balances
      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const tipFinalSol = await provider.connection.getBalance(tipAccount);

      // Assertions
      assert.equal(
        vaultFinalSol,
        vaultInitialSol - settleAmount,
        "Vault balance should be reduced"
      );

      assert.equal(
        tipFinalSol,
        tipInitialSol + settleAmount,
        "Tip account balance should increase"
      );
    });

    it("Successfully settles to different tip accounts", async () => {
      const settleAmount = 100 * anchor.web3.LAMPORTS_PER_SOL;

      // Test settling to tip account index 3
      const tipAccount = tipAccounts[3];
      const vaultInitialSol = await provider.connection.getBalance(userVault);
      const tipInitialSol = await provider.connection.getBalance(tipAccount);

      await program.methods
        .settlePayment(
          new BN(2),
          new BN(1),
          new BN(settleAmount)
        )
        .accounts({
          tipAccount: tipAccount,
        })
        .rpc();

      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const tipFinalSol = await provider.connection.getBalance(tipAccount);

      assert.equal(
        vaultFinalSol,
        vaultInitialSol - settleAmount,
        "Vault balance should be reduced"
      );
      assert.equal(
        tipFinalSol,
        tipInitialSol + settleAmount,
        "Tip account balance should increase"
      );
    });

    it("Fails with invalid tip account", async () => {
      const invalidTipAccount = anchor.web3.Keypair.generate().publicKey;
      const settleAmount = 100 * anchor.web3.LAMPORTS_PER_SOL;

      try {
        await program.methods
          .settlePayment(
            new BN(3),
            new BN(1),
            new BN(settleAmount)
          )
          .accounts({
            tipAccount: invalidTipAccount,
          })
          .rpc();
        assert.fail("Should have failed with InvalidTipAccount error");
      } catch (err) {
        assert.include(
          err.message,
          "InvalidTipAccount",
          "Should fail with InvalidTipAccount error"
        );
      }
    });

    it("Fails with insufficient balance", async () => {
      const vaultBalance = await provider.connection.getBalance(userVault);
      const excessiveAmount =
        vaultBalance + 1000 * anchor.web3.LAMPORTS_PER_SOL;

      try {
        await program.methods
          .settlePayment(
            new BN(4),
            new BN(1),
            new BN(excessiveAmount)
          )
          .accounts({
            tipAccount: tipAccounts[0],
          })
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
      const zeroAmount = new BN(0);

      try {
        await program.methods
          .settlePayment(new BN(5), new BN(1), zeroAmount)
          .accounts({
            tipAccount: tipAccounts[0],
          })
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

    it("Works with different slot/nonce values for uniqueness", async () => {
      const settleAmount = 50 * anchor.web3.LAMPORTS_PER_SOL;
      const tipAccount = tipAccounts[0];

      // First settlement
      const vaultInitial1 = await provider.connection.getBalance(userVault);
      await program.methods
        .settlePayment(
          new BN(100),
          new BN(1),
          new BN(settleAmount)
        )
        .accounts({
          tipAccount: tipAccount,
        })
        .rpc();

      // Second settlement with different slot/nonce
      const vaultInitial2 = await provider.connection.getBalance(userVault);
      await program.methods
        .settlePayment(
          new BN(100),
          new BN(2),
          new BN(settleAmount)
        )
        .accounts({
          tipAccount: tipAccount,
        })
        .rpc();

      const vaultFinal = await provider.connection.getBalance(userVault);

      // Both settlements should have succeeded
      assert.equal(
        vaultFinal,
        vaultInitial1 - 2 * settleAmount,
        "Both settlements should reduce vault balance"
      );
    });
  });

  describe("initiate_closure", () => {
    beforeEach(async () => {
      // Deposit to ensure vault exists and any pending closure is cancelled
      const depositAmount = new BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully initiates account closure", async () => {
      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Execute the initiate_closure instruction and record the epoch
      const txSig = await program.methods.initiateClosure().rpc();
      await provider.connection.confirmTransaction(txSig);
      const txEpoch = await getEpochForTransaction(txSig);

      // Record the final vault balance and vault state
      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const vaultData = await program.account.userVault.fetch(userVault);

      // Assert: balance has not changed
      assert.equal(
        vaultFinalSol,
        vaultInitialSol,
        "Vault amount should not change"
      );

      // Assert: the current epoch is stored as the closing epoch
      assert.equal(
        vaultData.closingEpoch.toNumber(),
        txEpoch,
        "Closing epoch should be the epoch in which closure was initiated"
      );
    });

    it("Fails when account is already marked for closure", async () => {
      // Initiate closure once
      const txSig = await program.methods.initiateClosure().rpc();
      await provider.connection.confirmTransaction(txSig);

      // Second initiation should fail
      try {
        await program.methods.initiateClosure().rpc();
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

  describe("finalize_closure", () => {
    beforeEach(async () => {
      // Deposit to ensure vault exists and any pending closure is cancelled
      const depositAmount = new BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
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

    it("Fails when still in same epoch (or before settlement margin)", async () => {
      // If we're near the epoch boundary, wait for the next epoch so the
      // epoch doesn't roll over between initiateClosure and finalizeClosure.
      let epochInfo = await provider.connection.getEpochInfo("confirmed");
      if (epochInfo.slotIndex > epochInfo.slotsInEpoch - 4) {
        await waitForNextEpoch();
      }

      // Initiate closure
      await program.methods.initiateClosure().rpc();

      // Try to finalize immediately (same epoch, no margin elapsed)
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

    it("Successfully closes account and returns funds after next epoch", async () => {
      const userInitialSol = await provider.connection.getBalance(user);
      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Initiate closure
      await program.methods.initiateClosure().rpc();

      // Wait for the epoch to roll over (requires testing feature + short slots_per_epoch)
      await waitForNextEpoch();

      // Wait until we're at least CLOSURE_SETTLEMENT_SLOTS into the current epoch
      // (but not near the end, to avoid the tx landing in the next epoch).
      let epochInfo = await provider.connection.getEpochInfo("confirmed");
      while (
        epochInfo.slotIndex < CLOSURE_SETTLEMENT_SLOTS ||
        epochInfo.slotIndex > epochInfo.slotsInEpoch - 4
      ) {
        await new Promise((resolve) => setTimeout(resolve, 400));
        epochInfo = await provider.connection.getEpochInfo("confirmed");
      }

      // Finalize the closure
      await program.methods.finalizeClosure().rpc();

      // Verify vault account is closed (no longer exists)
      const vaultAccountInfo = await provider.connection.getAccountInfo(
        userVault
      );
      assert.isNull(vaultAccountInfo, "Vault account should be closed");

      // Verify user received their vault balance back (minus tx fees)
      const userFinalSol = await provider.connection.getBalance(user);
      assert.isAbove(
        userFinalSol,
        userInitialSol + vaultInitialSol - 50000, // Allow for tx fees
        "User should have received vault funds back"
      );
    });

    // Regression for the SFT-2192 finding: pre-fix the slot margin re-applied at
    // the start of every epoch, so finalizing in the first CLOSURE_SETTLEMENT_SLOTS
    // of epoch closing_epoch+2 (or later) would falsely fail with UnripeForClosing.
    it("Allows finalize at the start of epochs after the first eligible one", async () => {
      // Avoid the same race the prior test guards against: ensure initiateClosure
      // doesn't bleed into the next epoch on its own.
      let epochInfo = await provider.connection.getEpochInfo("confirmed");
      if (epochInfo.slotIndex > epochInfo.slotsInEpoch - 4) {
        await waitForNextEpoch();
      }

      const initiateSig = await program.methods.initiateClosure().rpc();
      const closingEpoch = await getEpochForTransaction(initiateSig);

      // Wait past the first eligible epoch (closing_epoch + 1) so we land in
      // closing_epoch + 2 — where the slot margin must no longer apply.
      while (
        (await provider.connection.getEpochInfo("confirmed")).epoch <
        closingEpoch + 2
      ) {
        await new Promise((resolve) => setTimeout(resolve, 400));
      }

      // Don't wait for the slot margin to elapse — finalize immediately. Pre-fix
      // this would fail with UnripeForClosing for the first 16 slots of the epoch.
      await program.methods.finalizeClosure().rpc();

      const vaultAccountInfo = await provider.connection.getAccountInfo(
        userVault
      );
      assert.isNull(vaultAccountInfo, "Vault account should be closed");
    });
  });

  // Regression for the SETTLE_PAYMENT_CU_LIMIT=10K bug: pre-fix, `settle_payment`'s
  // `find_program_address` call burned ~1.5K CU per bump iteration, so users whose
  // canonical bump was <= 253 exhausted the CU budget. After persisting `bump` on
  // `UserVault`, settlement must succeed within 10K CU regardless of bump value.
  describe("settle_payment with low canonical bump", () => {
    it("succeeds within 10K CU when canonical bump is < 255", async () => {
      // Grind for a keypair whose user-vault PDA has a low canonical bump.
      const TARGET_MAX_BUMP = 250;
      let testUser: anchor.web3.Keypair | null = null;
      let testVault: anchor.web3.PublicKey | null = null;
      let canonicalBump = 255;
      for (let i = 0; i < 5000; i++) {
        const candidate = anchor.web3.Keypair.generate();
        const [pda, bump] = anchor.web3.PublicKey.findProgramAddressSync(
          [Buffer.from("user-vault"), candidate.publicKey.toBuffer()],
          program.programId
        );
        if (bump <= TARGET_MAX_BUMP) {
          testUser = candidate;
          testVault = pda;
          canonicalBump = bump;
          break;
        }
      }
      if (!testUser) {
        throw new Error(
          `Could not find a keypair with canonical bump <= ${TARGET_MAX_BUMP}`
        );
      }

      // Fund the new user.
      const airdropSig = await provider.connection.requestAirdrop(
        testUser.publicKey,
        10 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropSig);

      // Deposit to create the vault (writes the canonical bump on `UserVault`).
      await program.methods
        .deposit(new anchor.BN(2 * anchor.web3.LAMPORTS_PER_SOL))
        .accounts({ user: testUser.publicKey })
        .signers([testUser])
        .rpc();

      const vaultAfterDeposit = await program.account.userVault.fetch(
        testVault!
      );
      assert.equal(
        vaultAfterDeposit.bump,
        canonicalBump,
        "Stored bump should match the canonical bump derived off-chain"
      );

      // Build settle_payment with a 10K CU limit — matches SETTLE_PAYMENT_CU_LIMIT
      // in raiku-sdk that customers actually attach in production.
      const tipAccounts = deriveTipPaymentPDAs();
      const settleIx = await program.methods
        .settlePayment(
          new anchor.BN(9999),
          new anchor.BN(1),
          new anchor.BN(1 * anchor.web3.LAMPORTS_PER_SOL)
        )
        .accounts({
          user: testUser.publicKey,
          tipAccount: tipAccounts[0],
        })
        .instruction();

      const tx = new anchor.web3.Transaction()
        .add(
          anchor.web3.ComputeBudgetProgram.setComputeUnitLimit({
            units: 10_000,
          })
        )
        .add(settleIx);

      // Pre-fix: this throws "exceeded CUs meter at BPF instruction" on this user.
      // Post-fix: this lands successfully.
      await provider.sendAndConfirm(tx, [testUser]);
    });
  });

  describe("deposit cancels closure", () => {
    before(async () => {
      // Ensure vault exists
      const depositAmount = new BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Deposit cancels pending closure", async () => {
      // Initiate closure
      await program.methods.initiateClosure().rpc();

      // Verify closure is pending
      let vaultData = await program.account.userVault.fetch(userVault);
      assert.isNotNull(vaultData.closingEpoch, "Closure should be pending");

      // Make a deposit
      const depositAmount = new BN(50 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();

      // Verify closure is cancelled
      vaultData = await program.account.userVault.fetch(userVault);
      assert.isNull(
        vaultData.closingEpoch,
        "Closure should be cancelled after deposit"
      );
    });
  });
});
