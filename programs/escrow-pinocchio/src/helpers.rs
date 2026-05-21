use bytemuck::{AnyBitPattern, Pod};
use pinocchio::{error::ProgramError, AccountView, Address, ProgramResult};
use solana_account_view::{Ref, RefMut};

pub trait Instruction {
    const DISCRIMINATOR: [u8; 8];
    fn invoke(self, program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult;
}

pub trait FromData: Sized {
    fn from_data(data: &[u8]) -> Result<Option<Self>, ProgramError>;
}

impl<T> FromData for T
where
    T: Instruction + AnyBitPattern,
{
    fn from_data(data: &[u8]) -> Result<Option<Self>, ProgramError> {
        if data[..8] != Self::DISCRIMINATOR {
            return Ok(None);
        }
        if data[8..].len() != core::mem::size_of::<T>() {
            return Err(ProgramError::InvalidInstructionData);
        }
        Ok(Some(bytemuck::cast_slice::<u8, T>(&data[8..])[0]))
    }
}

pub trait AccountViewExt {
    //fn set_data<T: Pod>(&mut self, data: T) -> ProgramResult;
    fn data<T: Pod>(&self) -> Result<Ref<'_, T>, ProgramError>;
    fn data_mut<T: Pod>(&mut self) -> Result<RefMut<'_, T>, ProgramError>;
}

impl AccountViewExt for AccountView {
    // fn set_data<T: Pod>(&mut self, data: T) -> ProgramResult {
    //     let mut data_buf = self.try_borrow_mut()?;
    //     let data_slice = &[data];
    //     let byte_slice = bytemuck::cast_slice(data_slice);
    //     if byte_slice.len() != data_buf.len() {
    //         return Err(ProgramError::InvalidAccountData);
    //     }
    //     data_buf.copy_from_slice(byte_slice);
    //     Ok(())
    // }

    fn data_mut<T: Pod>(&mut self) -> Result<RefMut<'_, T>, ProgramError> {
        self.try_borrow_mut()
            .map(|borrow| RefMut::map(RefMut::map(borrow, bytemuck::cast_slice_mut), |s| &mut s[0]))
    }

    fn data<T: Pod>(&self) -> Result<Ref<'_, T>, ProgramError> {
        self.try_borrow().map(|borrow| Ref::map(Ref::map(borrow, bytemuck::cast_slice), |s| &s[0]))
    }
}
