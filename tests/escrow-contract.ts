import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { EscrowContract } from "../target/types/escrow_contract";
import { assert } from "chai";
import { LAMPORTS_PER_SOL } from '@solana/web3.js';



describe("escrow contract", () => {
  anchor.setProvider(anchor.AnchorProvider.env());

  const program = anchor.workspace.escrowContract as Program<EscrowContract>;
  const provider = anchor.AnchorProvider.env();

 function loadMarketplaceServiceKeypair(): anchor.web3.Keypair {
    const keypairJson = process.env.RAIKU_MARKETPLACE_SERVICE_KEYPAIR;
    if (!keypairJson) {
      throw new Error("RAIKU_MARKETPLACE_SERVICE_KEYPAIR environment variable not set");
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
      throw new Error("RAIKU_TREASURY_KEYPAIRS must be an array of 1 keypair array");
    }
    return keypairs.map((kp: number[]) =>
      anchor.web3.Keypair.fromSecretKey(new Uint8Array(kp))
    );
  }

  it("Deposits SOL into escrow successfully", async () => {
    const depositAmount = 500 * LAMPORTS_PER_SOL; // 500 tokens
    const user = provider.wallet.publicKey;

    let user_initial_sol_balance = await provider.connection.getBalance(user);
    assert.isAbove(user_initial_sol_balance, depositAmount);

    // Make the deposit
    await program.methods.deposit(new anchor.BN(depositAmount)).rpc();

    const [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("user-vault"), user.toBuffer()],
      program.programId
    );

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

    // Check that the user's balance has decreased and the vault's balance has increased.
    let user_final_sol_balance = await provider.connection.getBalance(user);
    let vault_final_sol_balance = await provider.connection.getBalance(userVault);

    //TODO They are not exactly equal because of gas fees. But they should be close.
    // This test doesn't ensure that they are close. Is there a way to estimate gas fees?
    assert.isBelow(
      user_final_sol_balance,
      user_initial_sol_balance - depositAmount,
      "User token balance should be reduced"
    );

    //TODO I thought this one would be exactly equal, but I found that the vault has _extra_ sol.
    // Is this because of the minimum balance for the storage? What is the proper way to test this?
    // 1) escrow contract
    //  Deposits SOL into escrow successfully:

    // Vault token balance should match deposit amount
    // + expected - actual

    // -500001224960
    // +500000000000
    assert.equal(
      vault_final_sol_balance,
      depositAmount,
      "Vault token balance should match deposit amount"
    );
  });

  // describe("settle_payment", () => {
  //   let user: anchor.web3.PublicKey;
  //   let userVault: anchor.web3.PublicKey;
  //   let vaultTokenAccount: anchor.web3.PublicKey;
  //   let treasuryAccounts: anchor.web3.PublicKey[];
  //   let marketplaceServiceKeypair: anchor.web3.Keypair;

  //   before(async () => {
  //     marketplaceServiceKeypair = loadMarketplaceServiceKeypair();
  //     const treasuryKeypairs = loadTreasuryKeypairs();

  //     // Airdrop SOL to marketplace service for transaction fees
  //     const airdropSig = await provider.connection.requestAirdrop(
  //       marketplaceServiceKeypair.publicKey,
  //       2 * anchor.web3.LAMPORTS_PER_SOL
  //     );
  //     await provider.connection.confirmTransaction(airdropSig);

  //     // Create treasury token accounts and airdrop SOL to treasury owners
  //     treasuryAccounts = [];
  //     for (let i = 0; i < treasuryKeypairs.length; i++) {
  //       const treasuryKeypair = treasuryKeypairs[i];

  //       // Airdrop SOL to treasury owner for rent exemption
  //       const treasuryAirdropSig = await provider.connection.requestAirdrop(
  //         treasuryKeypair.publicKey,
  //         anchor.web3.LAMPORTS_PER_SOL
  //       );
  //       await provider.connection.confirmTransaction(treasuryAirdropSig);

  //       // Create token account for this treasury
  //       const treasuryTokenAccount = await createAccount(
  //         provider.connection,
  //         provider.wallet.payer,
  //         raikuMint,
  //         treasuryKeypair.publicKey
  //       );

  //       treasuryAccounts.push(treasuryTokenAccount);
  //     }

  //     user = provider.wallet.publicKey;
  //     const userTokenAccountInfo = await getOrCreateAssociatedTokenAccount(
  //       provider.connection,
  //       provider.wallet.payer,
  //       raikuMint,
  //       user
  //     );
  //     const userTokenAccount = userTokenAccountInfo.address;

  //     const mintAmount = 10000 * 10 ** 9;
  //     await mintTo(
  //       provider.connection,
  //       provider.wallet.payer,
  //       raikuMint,
  //       userTokenAccount,
  //       provider.wallet.publicKey,
  //       mintAmount
  //     );

  //     // Deposit to vault
  //     const depositAmount = new anchor.BN(5000 * 10 ** 9);
  //     await program.methods.deposit(depositAmount).rpc();

  //     // Derive PDAs
  //     [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
  //       [Buffer.from("user-vault"), user.toBuffer()],
  //       program.programId
  //     );

  //     vaultTokenAccount = anchor.utils.token.associatedAddress({
  //       mint: raikuMint,
  //       owner: userVault,
  //     });
  //   });

  //   it("Successfully settles payment to treasury", async () => {
  //     const settleAmount = new anchor.BN(1000 * 10 ** 9);

  //     const vaultBefore = await program.account.userVault.fetch(userVault);
  //     const vaultTokenBefore = await getAccount(
  //       provider.connection,
  //       vaultTokenAccount
  //     );
  //     const treasuryTokenBefore = await getAccount(
  //       provider.connection,
  //       treasuryAccounts[0]
  //     );

  //     await program.methods
  //       .settlePayment(user, settleAmount)
  //       .accounts({
  //         marketplaceAuthority: marketplaceServiceKeypair.publicKey,
  //         treasuryTokenAccount: treasuryAccounts[0],
  //       })
  //       .signers([marketplaceServiceKeypair])
  //       .rpc();

  //     const vaultAfter = await program.account.userVault.fetch(userVault);
  //     assert.equal(
  //       vaultAfter.depositedAmount.toString(),
  //       vaultBefore.depositedAmount.sub(settleAmount).toString(),
  //       "Vault deposited_amount should be reduced"
  //     );

  //     const vaultTokenAfter = await getAccount(
  //       provider.connection,
  //       vaultTokenAccount
  //     );
  //     const treasuryTokenAfter = await getAccount(
  //       provider.connection,
  //       treasuryAccounts[0]
  //     );

  //     assert.equal(
  //       vaultTokenAfter.amount.toString(),
  //       (
  //         BigInt(vaultTokenBefore.amount.toString()) -
  //         BigInt(settleAmount.toString())
  //       ).toString(),
  //       "Vault token balance should be reduced"
  //     );
  //     assert.equal(
  //       treasuryTokenAfter.amount.toString(),
  //       (
  //         BigInt(treasuryTokenBefore.amount.toString()) +
  //         BigInt(settleAmount.toString())
  //       ).toString(),
  //       "Treasury token balance should increase"
  //     );
  //   });

  //   it("Fails when called by unauthorized account", async () => {
  //     const unauthorizedKeypair = anchor.web3.Keypair.generate();

  //     const airdropSig = await provider.connection.requestAirdrop(
  //       unauthorizedKeypair.publicKey,
  //       anchor.web3.LAMPORTS_PER_SOL
  //     );
  //     await provider.connection.confirmTransaction(airdropSig);

  //     const settleAmount = new anchor.BN(100 * 10 ** 9);

  //     try {
  //       await program.methods
  //         .settlePayment(user, settleAmount)
  //         .accounts({
  //           marketplaceAuthority: unauthorizedKeypair.publicKey,
  //           treasuryTokenAccount: treasuryAccounts[0],
  //         })
  //         .signers([unauthorizedKeypair])
  //         .rpc();
  //       assert.fail("Should have failed with unauthorized error");
  //     } catch (err) {
  //       assert.include(
  //         err.message,
  //         "UnauthorizedMarketplace",
  //         "Should fail with UnauthorizedMarketplace error"
  //       );
  //     }
  //   });

  //   it("Fails with insufficient balance", async () => {
  //     const vaultBalance = await program.account.userVault.fetch(userVault);
  //     const excessiveAmount = vaultBalance.depositedAmount.add(
  //       new anchor.BN(1000 * 10 ** 9)
  //     );

  //     try {
  //       await program.methods
  //         .settlePayment(user, excessiveAmount)
  //         .accounts({
  //           marketplaceAuthority: marketplaceServiceKeypair.publicKey,
  //           treasuryTokenAccount: treasuryAccounts[0],
  //         })
  //         .signers([marketplaceServiceKeypair])
  //         .rpc();
  //       assert.fail("Should have failed with insufficient balance error");
  //     } catch (err) {
  //       assert.include(
  //         err.message,
  //         "InsufficientBalance",
  //         "Should fail with InsufficientBalance error"
  //       );
  //     }
  //   });

  //   it("Fails with zero amount", async () => {
  //     const zeroAmount = new anchor.BN(0);

  //     try {
  //       await program.methods
  //         .settlePayment(user, zeroAmount)
  //         .accounts({
  //           marketplaceAuthority: marketplaceServiceKeypair.publicKey,
  //           treasuryTokenAccount: treasuryAccounts[0],
  //         })
  //         .signers([marketplaceServiceKeypair])
  //         .rpc();
  //       assert.fail("Should have failed with invalid amount error");
  //     } catch (err) {
  //       assert.include(
  //         err.message,
  //         "InvalidAmount",
  //         "Should fail with InvalidAmount error"
  //       );
  //     }
  //   });
  // });
});
