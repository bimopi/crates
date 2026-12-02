
/// Paquetes del cliente de la fase 6. `None` si el id no es de los suyos.
pub fn decode(
    id: i32,
    reader: &mut Reader<'_>,
) -> Result<Option<ProgressionServerbound>, CodecError> {
    Ok(Some(match id {
        SERVERBOUND_RENAME_ITEM => ProgressionServerbound::RenameItem {
            name: reader.read_string(32767)?,
        },
        SERVERBOUND_SEEN_ADVANCEMENTS => {
            let action = reader.read_varint()?;
            let tab = if action == 0 {
                Some(reader.read_string(32767)?)
            } else {
                None
            };
            ProgressionServerbound::SeenAdvancements {
                opened: action == 0,
                tab,
            }
        }
        SERVERBOUND_RECIPE_BOOK_CHANGE_SETTINGS => {
            ProgressionServerbound::RecipeBookChangeSettings {
                book: reader.read_varint()?,
                open: reader.read_bool()?,
                filtering: reader.read_bool()?,
            }
        }
        SERVERBOUND_RECIPE_BOOK_SEEN_RECIPE => ProgressionServerbound::RecipeBookSeenRecipe {
            recipe: reader.read_varint()?,
        },
        SERVERBOUND_PLACE_RECIPE => ProgressionServerbound::PlaceRecipe {
            container_id: reader.read_varint()?,
            recipe: reader.read_varint()?,
            use_max: reader.read_bool()?,
        },
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::BlockCoord;

    #[test]
    fn container_packets_use_the_26_3_layout() {
        let mut out = Vec::new();
        encode(
            &mut out,
            &ProgressionPacket::ContainerData {
                container_id: 3,
                property: 2,
                value: 100,
            },
        );
        assert_eq!(out, vec![0x13, 3, 0, 2, 0, 100]);
        let mut out = Vec::new();
        encode(
            &mut out,
            &ProgressionPacket::OpenScreen {
                container_id: 1,
                menu_type: 2,
                title: "container.chest".into(),
            },
        );
        assert_eq!(&out[..3], &[0x3c, 1, 2]);
        assert_eq!(out[3], TAG_COMPOUND);
        let mut out = Vec::new();
        encode(
            &mut out,
            &ProgressionPacket::BlockEvent {
                position: BlockCoord::new(0, 64, 0),
                action: 1,
                param: 1,
                block: 200,
            },
        );
        assert_eq!(out[0], 0x07);
        assert_eq!(&out[9..], &[1, 1, 0xc8, 0x01]);
    }

    #[test]
    fn json_text_becomes_a_compound() {
        let nbt = text_nbt(r#"{"translate":"advancements.story.root.title"}"#);
        assert_eq!(nbt[0], TAG_COMPOUND);
        assert_eq!(nbt[1], TAG_STRING);
        assert_eq!(*nbt.last().unwrap(), TAG_END);
        assert_eq!(text_nbt("\"hola\"")[0], TAG_STRING);
    }

    #[test]
    fn rename_and_seen_advancements_decode() {
        let mut reader = Reader::new(&[3, b'a', b'b', b'c']);
        assert_eq!(
            decode(SERVERBOUND_RENAME_ITEM, &mut reader).unwrap(),
            Some(ProgressionServerbound::RenameItem { name: "abc".into() })
        );
        let mut reader = Reader::new(&[1]);
        assert_eq!(
            decode(SERVERBOUND_SEEN_ADVANCEMENTS, &mut reader).unwrap(),
            Some(ProgressionServerbound::SeenAdvancements {
                opened: false,
                tab: None
            })
        );
    }
}

pub fn encode(out: &mut Vec<u8>, packet: &ProgressionPacket) {
    match packet {
        ProgressionPacket::OpenScreen {
            container_id,
            menu_type,
            title,
        } => {
            varint::write(out, OPEN_SCREEN);
            varint::write(out, *container_id);
            varint::write(out, *menu_type);
            out.extend_from_slice(&translatable_nbt(title));
        }
        ProgressionPacket::ContainerClose { container_id } => {
            varint::write(out, CONTAINER_CLOSE);
            varint::write(out, *container_id);
        }
        ProgressionPacket::ContainerContent {
            container_id,
            state_id,
            slots,
            carried,
        } => {
            varint::write(out, CONTAINER_SET_CONTENT);
            varint::write(out, *container_id);
            varint::write(out, *state_id);
            varint::write(out, slots.len() as i32);
            for stack in slots {
                item::write(out, *stack);
            }
            item::write(out, *carried);
        }
        ProgressionPacket::ContainerSlot {
            container_id,
            state_id,
            slot,
            item: stack,
        } => {
            varint::write(out, CONTAINER_SET_SLOT);
            varint::write(out, *container_id);
            varint::write(out, *state_id);
            out.extend_from_slice(&slot.to_be_bytes());
            item::write(out, *stack);
        }
        ProgressionPacket::ContainerData {
            container_id,
            property,
            value,
        } => {
            varint::write(out, CONTAINER_SET_DATA);
            varint::write(out, *container_id);
            out.extend_from_slice(&property.to_be_bytes());
            out.extend_from_slice(&value.to_be_bytes());
        }
        ProgressionPacket::SetExperience {
            progress,
            level,
            total,
        } => {
            varint::write(out, SET_EXPERIENCE);
            out.extend_from_slice(&progress.to_be_bytes());
            varint::write(out, *level);
            varint::write(out, *total);
        }
        ProgressionPacket::AwardStats(stats) => {
            varint::write(out, AWARD_STATS);
            varint::write(out, stats.len() as i32);
            for (kind, id, value) in stats {
                varint::write(out, *kind);
                varint::write(out, *id);
                varint::write(out, *value);
            }
        }
        ProgressionPacket::BlockEvent {
            position: at,
            action,
            param,
            block,
        } => {
            varint::write(out, BLOCK_EVENT);
            out.extend_from_slice(&position::pack(*at).to_be_bytes());
            out.push(*action);
            out.push(*param);
            varint::write(out, *block);
        }
        ProgressionPacket::UpdateAdvancements {
            reset,
            added,
            removed,
            progress,
            show,
        } => {
            varint::write(out, UPDATE_ADVANCEMENTS);
            out.push(u8::from(*reset));
            varint::write(out, added.len() as i32);
            for advancement in added {
                write_advancement(out, advancement);
            }
            varint::write(out, removed.len() as i32);
            for id in removed {
                writer::write_string(out, id);
            }
            varint::write(out, progress.len() as i32);
            for (id, criteria) in progress {
                writer::write_string(out, id);
                varint::write(out, criteria.len() as i32);
                for (name, done) in criteria {
                    writer::write_string(out, name);
                    // `CriterionProgress`: instante opcional en milisegundos.
                    match done {
                        Some(at) => {
                            out.push(1);
                            out.extend_from_slice(&at.to_be_bytes());
                        }
                        None => out.push(0),
                    }
                }
            }
            out.push(u8::from(*show));
        }
        ProgressionPacket::RecipeBookAdd { entries, replace } => {
            let stations = stations();
            varint::write(out, RECIPE_BOOK_ADD);
            varint::write(out, entries.len() as i32);
            for entry in entries {
                write_recipe_display(out, entry, &stations);
            }
            out.push(u8::from(*replace));
        }
        ProgressionPacket::RecipeBookSettings(settings) => {
            varint::write(out, RECIPE_BOOK_SETTINGS);
            for (open, filtering) in settings {
                out.push(u8::from(*open));
                out.push(u8::from(*filtering));
            }
        }
        ProgressionPacket::UpdateRecipes {
            property_sets,
            stonecutter,
        } => {
            varint::write(out, UPDATE_RECIPES);
            varint::write(out, property_sets.len() as i32);
            for (key, items) in property_sets {
                writer::write_string(out, key);
                varint::write(out, items.len() as i32);
                for item in items {
                    varint::write(out, *item);
                }
            }
            varint::write(out, stonecutter.len() as i32);
            for (input, result) in stonecutter {
                write_holder_set(out, input);
                write_result(out, *result);
            }
        }
        ProgressionPacket::Sound {
            sound_id,
            category,
            x,
            y,
            z,
            volume,
            pitch,
            seed,
        } => {
            varint::write(out, SOUND);
            // `Holder<SoundEvent>` por registro: id + 1.
            varint::write(out, sound_id + 1);
            varint::write(out, *category);
            out.extend_from_slice(&((x * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&((y * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&((z * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&volume.to_be_bytes());
            out.extend_from_slice(&pitch.to_be_bytes());
            out.extend_from_slice(&seed.to_be_bytes());
        }
    }
}
