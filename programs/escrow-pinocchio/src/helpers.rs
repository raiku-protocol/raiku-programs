use bytemuck::{AnyBitPattern, Pod};
use pinocchio::{error::ProgramError, AccountView, Address, ProgramResult};
use solana_account_view::{Ref, RefMut};

pub trait Instruction {
    const DISCRIMINATOR: [u8; 8];
    fn invoke(self, program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult;
}

pub trait InstructionExt: Sized {
    fn from_data(data: &[u8]) -> Result<Option<Self>, ProgramError>;
    fn try_invoke(id: &Address, accounts: &mut [AccountView], data: &[u8])
        -> Option<ProgramResult>;
}

impl<T> InstructionExt for T
where
    T: Instruction + AnyBitPattern,
{
    fn from_data(data: &[u8]) -> Result<Option<Self>, ProgramError> {
        let (disc, data) = data.split_at_checked(8).ok_or(ProgramError::InvalidInstructionData)?;
        if disc != Self::DISCRIMINATOR {
            return Ok(None);
        }
        let t =
            bytemuck::try_from_bytes(&data).map_err(|_| ProgramError::InvalidInstructionData)?;
        Ok(Some(*t))
    }

    fn try_invoke(
        id: &Address,
        accounts: &mut [AccountView],
        data: &[u8],
    ) -> Option<ProgramResult> {
        match Self::from_data(data) {
            Ok(Some(instr)) => Some(instr.invoke(id, accounts)),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        }
    }
}

pub trait AccountViewExt {
    fn data<T: Pod>(&self) -> Result<Ref<'_, T>, ProgramError>;
    fn data_mut<T: Pod>(&mut self) -> Result<RefMut<'_, T>, ProgramError>;
}

impl AccountViewExt for AccountView {
    fn data_mut<T: Pod>(&mut self) -> Result<RefMut<'_, T>, ProgramError> {
        self.try_borrow_mut().and_then(|borrow| {
            RefMut::try_map(borrow, bytemuck::try_from_bytes_mut)
                .map_err(|_| ProgramError::InvalidInstructionData)
        })
    }

    fn data<T: Pod>(&self) -> Result<Ref<'_, T>, ProgramError> {
        self.try_borrow().and_then(|borrow| {
            Ref::try_map(borrow, bytemuck::try_from_bytes)
                .map_err(|_| ProgramError::InvalidInstructionData)
        })
    }
}
