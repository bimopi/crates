impl TreeConfig {

    fn fancy_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        tree_height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let height = tree_height + 2;
        let trunk_height = (f64::from(height) * 0.618).floor() as i32;
        self.place_below_trunk(ctx, (origin.0, origin.1 - 1, origin.2), placed);
        let clusters_per_y = 1.min((1.382 + (f64::from(height) / 13.0).powi(2)).floor() as i32);
        let trunk_top = origin.1 + trunk_height;
        let mut relative_y = height - 5;
        let mut coords: Vec<(Pos, i32)> =
            vec![((origin.0, origin.1 + relative_y, origin.2), trunk_top)];
        while relative_y >= 0 {
            let shape = tree_shape(height, relative_y);
            if shape >= 0.0 {
                for _ in 0..clusters_per_y {
                    let radius = f64::from(shape) * (f64::from(ctx.random.next_float()) + 0.328);
                    let angle = f64::from(ctx.random.next_float() * 2.0) * std::f64::consts::PI;
                    let x = radius * angle.sin() + 0.5;
                    let z = radius * angle.cos() + 0.5;
                    let start = (
                        origin.0 + x.floor() as i32,
                        origin.1 + relative_y - 1,
                        origin.2 + z.floor() as i32,
                    );
                    let end = (start.0, start.1 + 5, start.2);
                    if self.make_limb(ctx, start, end, false, placed) {
                        let dx = origin.0 - start.0;
                        let dz = origin.2 - start.2;
                        let branch_height =
                            f64::from(start.1) - f64::from(dx * dx + dz * dz).sqrt() * 0.381;
                        let branch_top = if branch_height > f64::from(trunk_top) {
                            trunk_top
                        } else {
                            branch_height as i32
                        };
                        let base = (origin.0, branch_top, origin.2);
                        if self.make_limb(ctx, base, start, false, placed) {
                            coords.push((start, base.1));
                        }
                    }
                }
            }
            relative_y -= 1;
        }
        self.make_limb(
            ctx,
            origin,
            (origin.0, origin.1 + trunk_height, origin.2),
            true,
            placed,
        );
        let trim = |local_y: i32| f64::from(local_y) >= f64::from(height) * 0.2;
        for (end, branch_base) in &coords {
            let base = (origin.0, *branch_base, origin.2);
            if base != *end && trim(branch_base - origin.1) {
                self.make_limb(ctx, base, *end, true, placed);
            }
        }
        coords
            .iter()
            .filter(|(_, base)| trim(base - origin.1))
            .map(|(pos, _)| Attachment::new(*pos, 0, false))
            .collect()
    }

    fn make_limb(
        &self,
        ctx: &mut Ctx<'_, '_>,
        start: Pos,
        end: Pos,
        place: bool,
        placed: &mut Placed,
    ) -> bool {
        if !place && start == end {
            return true;
        }
        let delta = (end.0 - start.0, end.1 - start.1, end.2 - start.2);
        let steps = delta.0.abs().max(delta.1.abs()).max(delta.2.abs());
        if steps == 0 {
            if place {
                self.place_log_axis(ctx, start, Some("y"), placed);
            }
            return true;
        }
        let (dx, dy, dz) = (
            delta.0 as f32 / steps as f32,
            delta.1 as f32 / steps as f32,
            delta.2 as f32 / steps as f32,
        );
        for i in 0..=steps {
            let pos = (
                start.0 + (0.5 + i as f32 * dx).floor() as i32,
                start.1 + (0.5 + i as f32 * dy).floor() as i32,
                start.2 + (0.5 + i as f32 * dz).floor() as i32,
            );
            if place {
                let xdiff = (pos.0 - start.0).abs();
                let zdiff = (pos.2 - start.2).abs();
                let max = xdiff.max(zdiff);
                let axis = if max > 0 {
                    if xdiff == max {
                        "x"
                    } else {
                        "z"
                    }
                } else {
                    "y"
                };
                self.place_log_axis(ctx, pos, Some(axis), placed);
            } else if !is_free(ctx, pos) {
                return false;
            }
        }
        true
    }

    // ---- copa -------------------------------------------------------------

    fn foliage_height(&self, ctx: &mut Ctx<'_, '_>, tree_height: i32) -> i32 {
        match &self.foliage_placer.kind {
            FoliageKind::Blob(height)
            | FoliageKind::Fancy(height)
            | FoliageKind::Bush(height)
            | FoliageKind::MegaJungle(height) => *height,
            FoliageKind::Spruce(trunk_height) => {
                4.max(tree_height - trunk_height.sample(ctx.random))
            }
            FoliageKind::Pine(height)
            | FoliageKind::MegaPine(height)
            | FoliageKind::RandomSpread(height, _)
            | FoliageKind::Cherry(height) => height.sample(ctx.random),
            FoliageKind::Acacia => 0,
            FoliageKind::DarkOak => 4,
        }
    }

    fn foliage_radius(&self, ctx: &mut Ctx<'_, '_>, trunk_height: i32) -> i32 {
        let base = self.foliage_placer.radius.sample(ctx.random);
        match self.foliage_placer.kind {
            FoliageKind::Pine(_) => base + ctx.random.next_int_bounded((trunk_height + 1).max(1)),
            _ => base,
        }
    }

    fn should_skip(
        &self,
        ctx: &mut Ctx<'_, '_>,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        match self.foliage_placer.kind {
            FoliageKind::Blob(_) | FoliageKind::Cherry(_) => {
                dx == radius && dz == radius && (ctx.random.next_int_bounded(2) == 0 || y == 0)
            }
            FoliageKind::Spruce(_) | FoliageKind::Pine(_) => {
                dx == radius && dz == radius && radius > 0
            }
            FoliageKind::MegaPine(_) | FoliageKind::MegaJungle(_) => {
                dx + dz >= 7 || dx * dx + dz * dz > radius * radius
            }
            FoliageKind::Acacia => {
                if y == 0 {
                    (dx > 1 || dz > 1) && dx != 0 && dz != 0
                } else {
                    dx == radius && dz == radius && radius > 0
                }
            }
            FoliageKind::Fancy(_) => {
                (dx as f32 + 0.5).powi(2) + (dz as f32 + 0.5).powi(2) > (radius * radius) as f32
            }
            FoliageKind::DarkOak => {
                if y == -1 && !double_trunk {
                    dx == radius && dz == radius
                } else {
                    y == 1 && dx + dz > radius * 2 - 2
                }
            }
            FoliageKind::Bush(_) => {
                dx == radius && dz == radius && ctx.random.next_int_bounded(2) == 0
            }
            FoliageKind::RandomSpread(..) => false,
        }
    }

    fn should_skip_signed(
        &self,
        ctx: &mut Ctx<'_, '_>,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        if matches!(self.foliage_placer.kind, FoliageKind::DarkOak)
            && y == 0
            && double_trunk
            && (dx == -radius || dx >= radius)
            && (dz == -radius || dz >= radius)
        {
            return true;
        }
        let (min_dx, min_dz) = if double_trunk {
            (dx.abs().min((dx - 1).abs()), dz.abs().min((dz - 1).abs()))
        } else {
            (dx.abs(), dz.abs())
        };
        self.should_skip(ctx, min_dx, y, min_dz, radius, double_trunk)
    }

    fn place_leaves_row(
        &self,
        ctx: &mut Ctx<'_, '_>,
        origin: Pos,
        radius: i32,
        y: i32,
        double_trunk: bool,
        placed: &mut Placed,
    ) {
        let offset = i32::from(double_trunk);
        for dx in -radius..=radius + offset {
            for dz in -radius..=radius + offset {
                if !self.should_skip_signed(ctx, dx, y, dz, radius, double_trunk) {
                    self.try_place_leaf(ctx, (origin.0 + dx, origin.1 + y, origin.2 + dz), placed);
                }
            }
        }
    }

    /// `FoliagePlacer.tryPlaceLeaf`.
    fn try_place_leaf(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) -> bool {
        let current = ctx.get(pos.0, pos.1, pos.2);
        let persistent = ctx.blocks.property(current, "persistent") == Some("true");
        if persistent || !valid_tree_pos(ctx, pos) {
            return false;
        }
        let Some(mut state) = self.foliage.state(ctx, pos.0, pos.1, pos.2) else {
            return false;
        };
        if ctx.blocks.property(state, "waterlogged").is_some() {
            let water = if ctx.is_water_source(current) {
                "true"
            } else {
                "false"
            };
            state = ctx
                .blocks
                .with_property(state, "waterlogged", water)
                .unwrap_or(state);
        }
        ctx.set(pos.0, pos.1, pos.2, state);
        placed.foliage.insert(pos);
        true
    }

    fn create_foliage(
        &self,
        ctx: &mut Ctx<'_, '_>,
        at: Attachment,
        foliage_height: i32,
        leaf_radius: i32,
        placed: &mut Placed,
    ) {
        let offset = self.foliage_placer.offset.sample(ctx.random);
        let pos = at.pos;
        let double = at.double_trunk;
        let with_offset = foliage_height + at.height_offset;
        match &self.foliage_placer.kind {
            FoliageKind::Blob(_) | FoliageKind::Cherry(_) => {
                let mut yo = offset;
                while yo >= offset - with_offset {
                    let radius = (leaf_radius + at.radius_offset - 1 - yo / 2).max(0);
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::Bush(_) => {
                let mut yo = offset;
                while yo >= offset - with_offset {
                    let radius = leaf_radius + at.radius_offset - 1 - yo;
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::Fancy(_) => {
                let mut yo = offset;
                while yo >= offset - foliage_height {
                    let radius =
                        leaf_radius + i32::from(yo != offset && yo != offset - foliage_height);
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::Spruce(_) => {
                let mut radius = ctx.random.next_int_bounded(2);
                let (mut max_radius, mut min_radius) = (1, 0);
                let mut yo = offset;
                while yo >= -with_offset {
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    if radius >= max_radius {
                        radius = min_radius;
                        min_radius = 1;
                        max_radius = (max_radius + 1).min(leaf_radius + at.radius_offset);
                    } else {
                        radius += 1;
                    }
                    yo -= 1;
                }
            }
            FoliageKind::Pine(_) => {
                let mut radius = 0;
                let mut yo = offset;
                while yo >= offset - with_offset {
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    if radius >= 1 && yo == offset - with_offset + 1 {
                        radius -= 1;
                    } else if radius < leaf_radius + at.radius_offset {
                        radius += 1;
                    }
                    yo -= 1;
                }
            }
            FoliageKind::MegaPine(_) => {
                let mut previous = 0;
                for yy in (pos.1 - with_offset + offset)..=(pos.1 + offset) {
                    let yo = pos.1 - yy;
                    let smooth = leaf_radius
                        + at.radius_offset
                        + (yo as f32 / with_offset.max(1) as f32 * 3.5).floor() as i32;
                    let jagged = if yo > 0 && smooth == previous && yy & 1 == 0 {
                        smooth + 1
                    } else {
                        smooth
                    };
                    self.place_leaves_row(ctx, (pos.0, yy, pos.2), jagged, 0, double, placed);
                    previous = smooth;
                }
            }
            FoliageKind::Acacia => {
                let top = (pos.0, pos.1 + offset, pos.2);
                self.place_leaves_row(
                    ctx,
                    top,
                    leaf_radius + at.radius_offset,
                    -1 - with_offset,
                    double,
                    placed,
                );
                self.place_leaves_row(ctx, top, leaf_radius - 1, -with_offset, double, placed);
                self.place_leaves_row(
                    ctx,
                    top,
                    leaf_radius + at.radius_offset - 1,
                    0,
                    double,
                    placed,
                );
            }
            FoliageKind::DarkOak => {
                let top = (pos.0, pos.1 + offset, pos.2);
                if double {
                    self.place_leaves_row(ctx, top, leaf_radius + 2, -1, double, placed);
                    self.place_leaves_row(ctx, top, leaf_radius + 3, 0, double, placed);
                    self.place_leaves_row(ctx, top, leaf_radius + 2, 1, double, placed);
                    if ctx.random.next_bool() {
                        self.place_leaves_row(ctx, top, leaf_radius, 2, double, placed);
                    }
                } else {
                    self.place_leaves_row(ctx, top, leaf_radius + 2, -1, double, placed);
                    self.place_leaves_row(ctx, top, leaf_radius + 1, 0, double, placed);
                }
            }
            FoliageKind::MegaJungle(_) => {
                let leaf_height = if double {
                    foliage_height
                } else {
                    1 + ctx.random.next_int_bounded(2)
                } + at.height_offset;
                let mut yo = offset;
                while yo >= offset - leaf_height {
                    let radius = leaf_radius + at.radius_offset + 1 - yo;
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::RandomSpread(_, attempts) => {
                for _ in 0..*attempts {
                    let r = leaf_radius.max(1);
                    let h = foliage_height.max(1);
                    let dx = ctx.random.next_int_bounded(r) - ctx.random.next_int_bounded(r);
                    let dy = ctx.random.next_int_bounded(h) - ctx.random.next_int_bounded(h);
                    let dz = ctx.random.next_int_bounded(r) - ctx.random.next_int_bounded(r);
                    self.try_place_leaf(ctx, (pos.0 + dx, pos.1 + dy, pos.2 + dz), placed);
                }
            }
        }
    }
}

fn alter_circle(ctx: &mut Ctx<'_, '_>, provider: &StateProvider, center: Pos, placed: &mut Placed) {
    for xx in -2i32..=2 {
        for zz in -2i32..=2 {
            if xx.abs() == 2 && zz.abs() == 2 {
                continue;
            }
            for dy in (-3..=2).rev() {
                let pos = (center.0 + xx, center.1 + dy, center.2 + zz);
                if let Some(state) = provider.state(ctx, pos.0, pos.1, pos.2) {
                    ctx.set(pos.0, pos.1, pos.2, state);
                    placed.decorations.insert(pos);
                    break;
                }
            }
        }
    }
}

/// `TreeFeature.updateLeaves`: la distancia de cada hoja al tronco más cercano (1–7),
/// para que no se deshagan solas con el tick aleatorio.
fn update_leaves(ctx: &mut Ctx<'_, '_>, placed: &Placed) {
    let mut distance: HashMap<Pos, i32> = HashMap::new();
    let mut frontier: Vec<Pos> = placed.trunks.iter().copied().collect();
    for &pos in &frontier {
        distance.insert(pos, 0);
    }
    for step in 1..7 {
        let mut next = Vec::new();
        for pos in frontier {
            for (dx, dy, dz) in [
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ] {
                let neighbor = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                if distance.contains_key(&neighbor) || !placed.foliage.contains(&neighbor) {
                    continue;
                }
                distance.insert(neighbor, step);
                next.push(neighbor);
            }
        }
        frontier = next;
    }
    for (pos, step) in distance {
        if step == 0 {
            continue;
        }
        let state = ctx.get(pos.0, pos.1, pos.2);
        if let Some(updated) = ctx
            .blocks
            .with_property(state, "distance", &step.to_string())
        {
            ctx.set(pos.0, pos.1, pos.2, updated);
        }
    }
}

/// `FancyTrunkPlacer.treeShape`.
fn tree_shape(height: i32, y: i32) -> f32 {
    if (y as f32) < height as f32 * 0.3 {
        return -1.0;
    }
    let radius = height as f32 / 2.0;
    let adjacent = radius - y as f32;
    let mut distance = (radius * radius - adjacent * adjacent).sqrt();
    if adjacent == 0.0 {
        distance = radius;
    } else if adjacent.abs() >= radius {
        return 0.0;
    }
    distance * 0.5
}
