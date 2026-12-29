//! Identifiers, and words for the types of partitions. The first three fields of a GUID are little-endian, and the text follows that.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

pub fn text(b: &[u8]) -> Vec<u8> {
    let mut s = String::new();
    for (n, i) in [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15].into_iter().enumerate() {
        if matches!(n, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        let _ = write!(s, "{:02x}", b.get(i).copied().unwrap_or(0));
    }
    s.into_bytes()
}

/// The word for a type, if it is one that is in use.
pub fn type_name(guid: &[u8]) -> Option<&'static str> {
    NAMES.iter().find(|(g, _)| g.as_bytes() == guid).map(|(_, name)| *name)
}

const NAMES: [(&str, &str); 36] = [
    ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "efi-system"),
    ("21686148-6449-6e6f-744e-656564454649", "bios-boot"),
    ("024dee41-33e7-11d3-9d69-0008c781f39f", "mbr-scheme"),
    ("9e1a2d38-c612-4316-aa26-8b49521e5a8b", "prep-boot"),
    ("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", "windows-data"),
    ("e3c9e316-0b5c-4db8-817d-f92df00215ae", "windows-reserved"),
    ("de94bba4-06d1-4d40-a16a-bfd50179d6ac", "windows-recovery"),
    ("5808c8aa-7e8f-42e0-85d2-e1e90434cfb3", "windows-ldm-metadata"),
    ("af9b60a0-1431-4f62-bc68-3311714a69ad", "windows-ldm-data"),
    ("e75caf8f-f680-4cee-afa3-b001e56efc2d", "windows-storage-spaces"),
    ("0fc63daf-8483-4772-8e79-3d69d8477de4", "linux"),
    ("0657fd6d-a4ab-43c4-84e5-0933c84b4f4f", "linux-swap"),
    ("e6d6d379-f507-44c2-a23c-238f2a3df928", "linux-lvm"),
    ("a19d880f-05fc-4d3b-a006-743f0f84911e", "linux-raid"),
    ("933ac7e1-2eb4-4f13-b844-0e14e2aef915", "linux-home"),
    ("3b8f8425-20e0-4f3b-907f-1a25a76f98e8", "linux-srv"),
    ("4d21b016-b534-45c2-a9fb-5c16e091fd2d", "linux-var"),
    ("44479540-f297-41b2-9af7-d131d5f0458a", "linux-root-x86"),
    ("4f68bce3-e8cd-4db1-96e7-fbcaf984b709", "linux-root-x86-64"),
    ("69dad710-2ce4-4e3c-b16c-21a1d49abed3", "linux-root-arm"),
    ("b921b045-1df0-41c3-af44-4c6f280d3fae", "linux-root-arm64"),
    ("bc13c2ff-59e6-4262-a352-b275fd6f7172", "linux-extended-boot"),
    ("ca7d7ccb-63ed-4c53-861c-1742536059cc", "luks"),
    ("7ffec5c9-2d00-49b7-8941-3ea10a5586b7", "dm-crypt"),
    ("fe3a2a5d-4f32-41a7-b725-accc3285a309", "chromeos-kernel"),
    ("3cb8e202-3b7e-47dd-8a3c-7ff2a13cfcec", "chromeos-root"),
    ("48465300-0000-11aa-aa11-00306543ecac", "hfs"),
    ("7c3457ef-0000-11aa-aa11-00306543ecac", "apfs"),
    ("426f6f74-0000-11aa-aa11-00306543ecac", "apple-boot"),
    ("6a898cc3-1dd2-11b2-99a6-080020736631", "zfs"),
    ("83bd6b9d-7f41-11dc-be0b-001560b84f0f", "freebsd-boot"),
    ("516e7cb4-6ecf-11d6-8ff8-00022d09712b", "freebsd-data"),
    ("516e7cb5-6ecf-11d6-8ff8-00022d09712b", "freebsd-swap"),
    ("516e7cb6-6ecf-11d6-8ff8-00022d09712b", "freebsd-ufs"),
    ("516e7cba-6ecf-11d6-8ff8-00022d09712b", "freebsd-zfs"),
    ("aa31e02a-400f-11db-9590-000c2911d1b8", "vmfs"),
];
